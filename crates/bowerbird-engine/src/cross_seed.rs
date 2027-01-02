//! Cross-seeding (BEHAVIORS 5.51): once a Download's files are placed, the same Release on
//! another Tracker is added to the client over those files and seeds there too. No search is made:
//! the Releases come from what was already found. One that differs only in small files goes the
//! way of [`crate::partial`].

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bowerbird_core::id::{JobId, ReleaseId, TitleId, TrackerId};
use bowerbird_core::plugin::{
    ClientDownload, ClientDownloadId, ClientState, DownloadClient, DownloadFile, DownloadFiles,
    DownloadState, FetchedLink, RemoveFiles, TorrentFile,
};
use bowerbird_core::store::StoreError;
use bowerbird_core::store::record;
use bowerbird_core::{
    ErrorKind, JobStep, Nudge, OperationError, PieceFile, Release, TorrentHashes, TorrentPieces,
    unambiguous_torrent_files,
};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::beside::Beside;
use crate::engine::{Engine, RETRY_SECONDS};
use crate::feed::Worked;
use crate::job::{
    self, JobRecord, NewStepResult, Seeding, SeedingOut, Stage, StepDetail, StepOutcome,
};
use crate::partial::{self, FILES_DIFFER, Partial, SeedFolderMade};
use crate::plugins::CrossSeedTo;
use crate::same_file::{plain, same_elsewhere};
use crate::security_settings::{self, SecuritySettings};
use crate::{feed, last_search};

/// Where a cross-seed stands in the client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CrossSeed {
    /// Stopped while the client checks its files.
    Checking,
    /// The same once more: its first check ended short, as when the client was restarted in it.
    CheckingAgain,
    /// Its check ended, and it downloads the files that were not held.
    Fetching,
    Seeding,
    /// A person asked it gone: the next round removes it.
    Canceled,
}

impl CrossSeed {
    pub(crate) fn is_checked(self) -> bool {
        matches!(self, Self::Checking | Self::CheckingAgain)
    }

    /// Not seeding yet: [`Engine::cross_seed`] follows it.
    pub(crate) fn is_unfinished(self) -> bool {
        self != Self::Seeding
    }
}

/// A Release to cross-seed from, waiting for its turn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct CrossSeedCandidate {
    /// Its link holds Secret markers, never a key.
    pub release: Release,
    /// Unix seconds: its Tracker did not answer or the client did not add it, so not before then.
    pub not_before: i64,
    /// Seconds of that wait. The next is twice as long, up to a day.
    pub waits: i64,
    /// Only a setting of the client's kept it out ([`DownloadClient::refuses_partial`]): looked at
    /// again once that is changed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub client_refused: bool,
}

impl CrossSeedCandidate {
    fn put_off(&mut self, now: i64) {
        self.waits = (self.waits * 2).clamp(RETRY_SECONDS, LONGEST_WAIT);
        self.not_before = now.saturating_add(self.waits);
    }
}

const LONGEST_WAIT: i64 = 86_400;

/// The link of each candidate asked for, beside the round. `None`: its Tracker turns down links.
pub(crate) type Links = Beside<(JobId, ReleaseId), (), Option<Result<FetchedLink, OperationError>>>;

/// One candidate's files read against its torrent, in a thread of their own. It keeps the torrent
/// file until the client took it, so waiting costs the Tracker no second call.
pub(crate) struct Comparing {
    job_id: JobId,
    release: Release,
    torrent: TorrentFile,
    hashes: TorrentHashes,
    files: Arc<Vec<PieceFile>>,
    /// Set for one that is not the very same.
    partial: Option<Partial>,
    /// What to try when a byte differs although every name and size is the same, or why not.
    or_partial: Result<(Vec<PieceFile>, Partial), Unfit>,
    holds_program: bool,
    pieces: Arc<TorrentPieces>,
    /// The Job's own Download.
    own: DownloadFiles,
    /// Ends the reading.
    stop: Arc<AtomicBool>,
    held: Held,
}

/// Why a Release is no Partial cross-seed.
enum Unfit {
    /// Its files.
    Files(String),
    /// The client's settings.
    ClientRefuses(String),
    /// The client answered with an error, which says nothing of the Release.
    ClientFailed(String),
}

impl Unfit {
    fn settled(self, next: &Next, now: i64) -> (Settled, Option<NewStepResult>) {
        match self {
            Self::Files(reason) => (Settled::Gone, Some(next.refused(reason))),
            Self::ClientRefuses(reason) => (Settled::ClientRefused, Some(next.refused(reason))),
            Self::ClientFailed(reason) => (Settled::PutOff(now), next.waiting(&reason)),
        }
    }
}

enum Held {
    Reading(tokio::task::JoinHandle<std::io::Result<bool>>),
    /// Every piece is there: to be added.
    Whole,
}

impl Comparing {
    fn seeding_out(&self, id: ClientDownloadId, now: i64) -> SeedingOut {
        SeedingOut {
            client_download_id: id,
            tracker_id: self.release.tracker_id.clone(),
            release_name: Some(self.release.name.clone()),
            since: now,
            removal_unanswered: false,
            unplaced: false,
            no_room: None,
            cross_seed: Some(CrossSeed::Checking),
            to_fetch: self.partial.as_ref().map(|partial| partial.to_fetch),
        }
    }

    /// Whether its Tracker still takes such a one, and it is within the limits.
    fn is_taken(&self, to: Option<CrossSeedTo>, limits: &SecuritySettings) -> bool {
        if self.holds_program && limits.refuse_programs.enabled {
            return false;
        }
        match (&self.partial, to) {
            (None, to) => to.is_some(),
            (Some(partial), Some(CrossSeedTo::Partial)) => {
                partial::past_limit(&self.pieces, partial.to_fetch, limits).is_none()
            }
            (Some(_), _) => false,
        }
    }
}

/// What the Job says of its cross-seed on `tracker_id`.
fn said(
    stage: Stage,
    tracker_id: &TrackerId,
    release_name: Option<String>,
    outcome: StepOutcome,
    reason: impl Into<String>,
) -> NewStepResult {
    let mut step = NewStepResult::new(stage, JobStep::CrossSeed, outcome, reason);
    step.release_name = release_name;
    step.detail = Some(Box::new(StepDetail::CrossSeeded {
        tracker_id: tracker_id.clone(),
    }));
    step
}

/// How long the files that were not held may take to arrive.
const FETCHES_WITHIN: i64 = 86_400;

/// How long a cross-seed may stay unlisted after its add, or still show its state from before the
/// check it was asked for.
const CHECK_STARTS_WITHIN: i64 = 60;

/// Adds to the Job its Release on other Trackers as its search and the Feeds found it. Asked when
/// the Release is chosen, as a search's answers count for 12 hours only, and again once its files
/// are placed.
pub(crate) fn find(
    connection: &Connection,
    record: &mut JobRecord,
    now: i64,
) -> Result<(), StoreError> {
    let searches = last_search::of_title(connection, &record.title_id)?;
    let found = (searches.into_iter())
        .filter(|search| search.fresh(now))
        .flat_map(|search| search.releases);
    let fed = match &record.release {
        Some(own) => feed::released(connection, &plain(&own.name))?,
        None => Vec::new(),
    };
    let found = found.chain(fed);
    offer(record, found.collect::<Vec<_>>().iter());
    Ok(())
}

/// Keeps those of `releases` that are the Job's own on another Tracker. Whether it kept any.
fn offer<'a>(record: &mut JobRecord, releases: impl Iterator<Item = &'a Release>) -> bool {
    let Some(own) = &record.release else {
        return false;
    };
    let candidates = record.cross_seeds.get_or_insert_default();
    let before = candidates.len();
    for release in releases {
        if same_elsewhere(own, release)
            && !(candidates.iter()).any(|known| known.release.id == release.id)
        {
            candidates.push(CrossSeedCandidate {
                release: release.clone(),
                not_before: 0,
                waits: 0,
                client_refused: false,
            });
        }
    }
    candidates.len() > before
}

/// A placed Job's next candidate, with its own Download.
struct Next {
    job_id: JobId,
    title_id: TitleId,
    stage: Stage,
    own: ClientDownloadId,
    candidate: CrossSeedCandidate,
}

impl Next {
    fn is(&self, comparing: &Comparing) -> bool {
        self.job_id == comparing.job_id && self.candidate.release.id == comparing.release.id
    }

    fn refused(&self, reason: String) -> NewStepResult {
        let Release {
            tracker_id, name, ..
        } = &self.candidate.release;
        let rejected = StepOutcome::Rejected;
        let reason = format!("not added: {reason}");
        said(self.stage, tracker_id, Some(name.clone()), rejected, reason)
    }

    /// Said once, not at each try.
    fn waiting(&self, reason: &str) -> Option<NewStepResult> {
        let Release {
            tracker_id, name, ..
        } = &self.candidate.release;
        let reason = format!("waiting: {reason}");
        let name = Some(name.clone());
        (self.candidate.waits == 0)
            .then(|| said(self.stage, tracker_id, name, StepOutcome::Ok, reason))
    }
}

/// Every candidate, those that wait too: the least put off first, so a link that never works holds
/// back its Tracker's others once only, then the oldest Job's.
fn waiting(connection: &Connection) -> Result<Vec<Next>, StoreError> {
    let mut next = Vec::new();
    for record in placed(connection)? {
        let (Some(own), Some(candidates)) = (record.client_download_id, record.cross_seeds) else {
            continue;
        };
        next.extend(candidates.into_iter().map(|candidate| Next {
            job_id: record.id.clone(),
            title_id: record.title_id.clone(),
            stage: record.stage,
            own: own.clone(),
            candidate,
        }));
    }
    next.sort_by_key(|next| next.candidate.waits);
    Ok(next)
}

/// The placed Jobs whose own Download still seeds, but those that chose no cross-seeds and
/// those of removed Titles.
fn placed(connection: &Connection) -> Result<Vec<JobRecord>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT id, body FROM job WHERE json_extract(body, '$.client_download_id') IS NOT NULL
             AND json_extract(body, '$.seeding_since') IS NOT NULL
             AND json_extract(body, '$.cross_seeds') IS NOT NULL
             AND title_id NOT IN
                 (SELECT id FROM title WHERE json_extract(title.body, '$.removed_at') IS NOT NULL)
         ORDER BY id",
    )?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, JobId>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    (rows.into_iter())
        .map(|(id, body)| record::decode("job", id.as_str(), &body))
        .collect()
}

/// What becomes of a candidate.
enum Settled {
    /// Tried again later than now.
    PutOff(i64),
    /// Not tried: its Tracker did not answer for another one just now. That is no fault of this
    /// one, so its own wait does not grow.
    Behind(i64),
    /// Not before a setting of the client's is changed.
    ClientRefused,
    /// Never again.
    Gone,
    /// Added, a Partial one in this folder of its own.
    Added(SeedingOut, Option<PathBuf>),
}

impl JobRecord {
    fn forget_candidate(&mut self, release_id: &ReleaseId) {
        if let Some(candidates) = &mut self.cross_seeds {
            candidates.retain(|candidate| candidate.release.id != *release_id);
        }
    }
}

/// Settles the Job's candidate `release_id`, `step` saying how.
fn settle(
    connection: &mut Connection,
    (job_id, release_id): (&JobId, &ReleaseId),
    settled: Settled,
    step: Option<&NewStepResult>,
) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    let mut record = job::read(&transaction, job_id)?;
    let candidates = record.cross_seeds.iter_mut().flatten();
    match settled {
        Settled::PutOff(now) => candidates
            .filter(|candidate| candidate.release.id == *release_id)
            .for_each(|candidate| candidate.put_off(now)),
        Settled::Behind(now) => candidates
            .filter(|candidate| candidate.release.id == *release_id)
            .for_each(|candidate| candidate.not_before = now.saturating_add(RETRY_SECONDS)),
        Settled::ClientRefused => candidates
            .filter(|candidate| candidate.release.id == *release_id)
            .for_each(|candidate| candidate.client_refused = true),
        Settled::Gone => record.forget_candidate(release_id),
        Settled::Added(added, own_folder) => {
            record.forget_candidate(release_id);
            let folders = record.seed_folders.iter_mut();
            for folder in folders.filter(|folder| own_folder.as_ref() == Some(&folder.path())) {
                folder.known_as(&added.client_download_id);
            }
            record.seeding_out.push(added);
        }
    }
    job::write(&transaction, &record)?;
    if let Some(step) = step {
        job::record_step(&transaction, job_id, step)?;
    }
    transaction.commit()?;
    Ok(())
}

/// The cross-seed `id`, not seeding yet, goes on to `stand` from `now` on.
fn goes_on(
    connection: &mut Connection,
    job_id: &JobId,
    id: &ClientDownloadId,
    (stand, now): (CrossSeed, i64),
    step: Option<&NewStepResult>,
) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    let mut record = job::read(&transaction, job_id)?;
    for out in &mut record.seeding_out {
        // Not over a cancel asked since it was read.
        if out.client_download_id == *id
            && (out.cross_seed).is_some_and(|now| now.is_unfinished() && now != CrossSeed::Canceled)
        {
            out.cross_seed = Some(stand);
            out.since = now;
        }
    }
    job::write(&transaction, &record)?;
    if let Some(step) = step {
        job::record_step(&transaction, job_id, step)?;
    }
    transaction.commit()?;
    Ok(())
}

/// Asks the next round to remove the Job's cross-seed `id`, which does not seed yet; `false` when
/// it was asked already.
pub(crate) fn ask_cancel(
    connection: &Connection,
    job_id: &JobId,
    id: &ClientDownloadId,
) -> Result<bool, StoreError> {
    let mut record = job::read(connection, job_id)?;
    let mut asked = None;
    for out in &mut record.seeding_out {
        if out.client_download_id == *id && out.cross_seed.is_some_and(CrossSeed::is_unfinished) {
            asked = Some(out.cross_seed.replace(CrossSeed::Canceled) != Some(CrossSeed::Canceled));
        }
    }
    let asked = asked.ok_or_else(|| {
        StoreError::Conflict(format!("job {job_id} has no unfinished cross-seed {id}"))
    })?;
    job::write(connection, &record)?;
    Ok(asked)
}

/// The Tracker of the Job's cross-seed `id` while it downloads. One still checked asked its Tracker
/// for nothing.
pub(crate) fn fetching_from(
    connection: &Connection,
    job_id: &JobId,
    id: &ClientDownloadId,
) -> Result<Option<TrackerId>, StoreError> {
    let seeding_out = job::read(connection, job_id)?.seeding_out;
    Ok((seeding_out.into_iter())
        .find(|out| out.client_download_id == *id && out.cross_seed == Some(CrossSeed::Fetching))
        .map(|out| out.tracker_id))
}

/// The `listed` files of a torrent where `own` has them, in the torrent's order. `None` unless
/// both hold the very same names and sizes.
fn same_files(listed: &[DownloadFile], own: &DownloadFiles) -> Option<Vec<PieceFile>> {
    let on_disk: HashSet<(PathBuf, u64)> = (own.files.iter())
        .map(|file| (file.path.clone(), file.bytes))
        .collect();
    let named: HashSet<(PathBuf, u64)> = (listed.iter())
        .map(|file| (own.save_path.join(&file.path), file.bytes))
        .collect();
    let same = !listed.is_empty() && named.len() == listed.len() && named == on_disk;
    let files = listed.iter().map(|file| PieceFile {
        bytes: file.bytes,
        held: Some(own.save_path.join(&file.path)),
    });
    same.then(|| files.collect())
}

/// What a look at one candidate came to.
enum Look {
    /// Its link is asked for.
    Asking,
    /// Its files are being read.
    Reading(Box<Comparing>),
    /// The client does not answer: every candidate waits.
    ClientDown,
    /// Its Tracker turns down links: not asked.
    Skipped,
    /// Its Tracker does not answer: it waits, and why.
    PutOff(String),
    /// Its files or the client rule it out, for now or for good.
    Unfit(Unfit),
    /// No cross-seed, and why, if a person is told.
    No(Option<String>),
}

/// The bytes the client has yet to download of it.
fn lacks(download: &ClientDownload) -> Option<u64> {
    let figures = &download.figures;
    let (bytes, done) = figures.bytes.zip(figures.bytes_done)?;
    bytes.checked_sub(done)
}

/// A candidate's torrent file against the Job's own Download.
struct Paired {
    torrent: TorrentFile,
    own: DownloadFiles,
    hashes: TorrentHashes,
    pieces: TorrentPieces,
    holds_program: bool,
    same: Option<Vec<PieceFile>>,
    partly: Result<(Vec<PieceFile>, Partial), Unfit>,
}

fn paired(
    torrent: TorrentFile,
    own: DownloadFiles,
    to: CrossSeedTo,
    (limits, allow_unchecked_files): (&SecuritySettings, bool),
) -> Result<Paired, Look> {
    let Some(hashes) = TorrentHashes::of(&torrent.0) else {
        return Err(Look::No(Some("the link is not a torrent file".into())));
    };
    let listed = unambiguous_torrent_files(&torrent.0);
    let (Some(listed), Some(pieces)) = (listed, TorrentPieces::of(&torrent.0)) else {
        return Err(Look::No(Some("its torrent file cannot be compared".into())));
    };
    let holds_program = security_settings::program(&listed).is_some();
    // The Job's own Download can hold one, taken while the switch was off.
    if let Some(program) = limits.refused_program(&listed, allow_unchecked_files) {
        let reason = security_settings::program_reason(&program);
        return Err(Look::Unfit(Unfit::Files(reason)));
    }
    let same = same_files(&listed, &own);
    let partly = match to {
        CrossSeedTo::Strict => Err(FILES_DIFFER.into()),
        CrossSeedTo::Partial => partial::pair(listed, &own, &pieces, limits),
    };
    Ok(Paired {
        torrent,
        own,
        hashes,
        pieces,
        holds_program,
        same,
        partly: partly.map_err(Unfit::Files),
    })
}

impl Engine {
    /// Keeps the Feeds' new Releases of the Trackers that are cross-seeded to: on the Jobs that
    /// seed them from another Tracker, and for the Downloads placed later.
    pub(crate) async fn cross_seeds_in(
        &self,
        releases: &[Release],
        now: i64,
    ) -> Result<(), StoreError> {
        let wanted: Vec<Release> = (releases.iter())
            .filter(|release| (self.inner.plugins.cross_seeding)(&release.tracker_id).is_some())
            .cloned()
            .collect();
        if wanted.is_empty() {
            return Ok(());
        }
        (self.inner.store)
            .call(move |c| {
                let transaction = c.transaction()?;
                feed::keep_released(&transaction, &wanted, now)?;
                for mut record in placed(&transaction)? {
                    if offer(&mut record, wanted.iter()) {
                        job::write(&transaction, &record)?;
                    }
                }
                Ok(transaction.commit()?)
            })
            .await
    }

    /// Starts or removes each cross-seed whose check ended, then looks at one candidate.
    /// Nothing new is added in Shadow. With `in_line`, reading the files is awaited here.
    pub(crate) async fn cross_seed(&self, now: i64, in_line: bool) {
        let Some(client) = (self.inner.plugins.download_client)() else {
            return;
        };
        let followed = match self.end_checks(client.as_ref(), now).await {
            Ok(()) => self.clear_seed_folders(client.as_ref()).await,
            failed => failed,
        };
        if let Err(error) = followed {
            tracing::warn!(%error, "following cross-seeds; retrying");
            return;
        }
        if self.inner.mode.is_shadow() {
            return;
        }
        if let Err(error) = self.next_cross_seed(client.as_ref(), now, in_line).await {
            tracing::error!(%error, "looking for cross-seeds");
        }
    }

    /// `Err` while the client does not answer.
    async fn end_checks(
        &self,
        client: &dyn DownloadClient,
        now: i64,
    ) -> Result<(), OperationError> {
        let mut checking = self.inner.store.call(move |c| job::seeding(c, now)).await?;
        checking.retain(|seeding| seeding.cross_seed.is_some_and(CrossSeed::is_unfinished));
        if checking.is_empty() {
            return Ok(());
        }
        let ids: Vec<ClientDownloadId> = (checking.iter())
            .map(|seeding| seeding.client_download_id.clone())
            .collect();
        let listed = client.downloads(&ids).await;
        self.client_said(&listed).await;
        let listed = listed?;
        for seeding in checking {
            let download = (listed.iter())
                .find(|download| download.client_download_id == seeding.client_download_id);
            self.end_check(client, &seeding, download, now).await?;
        }
        Ok(())
    }

    /// Whole, it is started. Short of a piece it is checked once more, since every byte was there
    /// when it was added, then removed, its files kept: started, it would download into files
    /// another Download seeds. A Partial one is started once it lacks no more than was counted: all
    /// it then writes into a held file is an edge piece. It has a day to get that.
    async fn end_check(
        &self,
        client: &dyn DownloadClient,
        seeding: &Seeding,
        download: Option<&ClientDownload>,
        now: i64,
    ) -> Result<(), OperationError> {
        let (job_id, id) = (&seeding.job_id, &seeding.client_download_id);
        let step = |outcome, reason: String| {
            let name = seeding.release_name.clone();
            let tracker_id = seeding.tracker_id.as_ref();
            tracker_id.map(|tracker_id| said(seeding.stage, tracker_id, name, outcome, reason))
        };
        let canceled = seeding.cross_seed == Some(CrossSeed::Canceled);
        let by_hand = canceled
            .then(|| step(StepOutcome::Rejected, "removed: canceled by hand".into()))
            .flatten();
        let Some(download) = download else {
            // Not listed yet, or someone removed it there.
            if now >= seeding.since + CHECK_STARTS_WITHIN {
                self.stop_seeding(job_id, id, seeding.hold, by_hand).await;
            }
            return Ok(());
        };
        if canceled {
            return self.end_cross_seed(client, seeding, by_hand).await;
        }
        let whole = download.progress >= 1.0;
        let fetching = seeding.cross_seed == Some(CrossSeed::Fetching);
        let halted = matches!(download.state, DownloadState::Paused | DownloadState::Error);
        let lacks_as_counted = (seeding.to_fetch)
            .is_some_and(|counted| whole || lacks(download).is_some_and(|lacks| lacks <= counted));
        let percent = (f64::from(download.progress) * 100.0).floor();
        let mut reason = format!("removed: the client found {percent}% of its files");
        match download.state {
            DownloadState::Completed if fetching && whole => {
                let step = step(StepOutcome::Ok, "seeding".into());
                return self.checked(seeding, (CrossSeed::Seeding, now), step).await;
            }
            _ if fetching && halted && self.has_left_own_folder(client, id).await? => {
                reason = "removed: the download client moved it to another folder".into();
            }
            DownloadState::Error if fetching => {
                reason = "removed: the download client reports an error".into();
            }
            _ if fetching && now < seeding.since + FETCHES_WITHIN => return Ok(()),
            _ if fetching => {
                reason = "removed: its other files did not arrive in 24 hrs".into();
            }
            DownloadState::Queued => return Ok(()),
            DownloadState::Paused | DownloadState::Error
                if !whole && now < seeding.since + CHECK_STARTS_WITHIN =>
            {
                return Ok(());
            }
            DownloadState::Completed | DownloadState::Paused
                if lacks_as_counted && !self.is_in_own_folder(client, id).await? =>
            {
                reason = "removed: the download client saves it in another folder".into();
            }
            DownloadState::Completed | DownloadState::Paused
                if lacks_as_counted || (whole && download.state == DownloadState::Completed) =>
            {
                let begun = client.start(id).await;
                self.client_said(&begun).await;
                begun?;
                let (stand, says) = match (whole, seeding.to_fetch) {
                    (true, None) => (CrossSeed::Seeding, "seeding from the same files"),
                    (true, Some(_)) => (CrossSeed::Seeding, "seeding"),
                    (false, _) => (CrossSeed::Fetching, "downloading its other files"),
                };
                let step = step(StepOutcome::Ok, says.into());
                return self.checked(seeding, (stand, now), step).await;
            }
            // One that runs is not: it would write into the files. Nor one in error: qBittorrent
            // can say it still checks that one until it is restarted.
            DownloadState::Paused | DownloadState::Completed
                if seeding.cross_seed == Some(CrossSeed::Checking) =>
            {
                let asked = client.check_again(id).await;
                self.client_said(&asked).await;
                asked?;
                let stand = (CrossSeed::CheckingAgain, now);
                return self.checked(seeding, stand, None).await;
            }
            _ => {}
        }
        let step = step(StepOutcome::Rejected, reason);
        self.end_cross_seed(client, seeding, step).await
    }

    /// Takes it out of the client, the held files kept. Its own folder goes the next round
    /// ([`Engine::clear_seed_folders`]).
    async fn end_cross_seed(
        &self,
        client: &dyn DownloadClient,
        seeding: &Seeding,
        step: Option<NewStepResult>,
    ) -> Result<(), OperationError> {
        let (job_id, id) = (&seeding.job_id, &seeding.client_download_id);
        if seeding.to_fetch.is_some() {
            self.remove_download((job_id, seeding.hold), id).await?;
        } else {
            let removed = client.remove(id, RemoveFiles::Keep).await;
            self.client_said(&removed).await;
            if let Err(error) = removed
                && error.kind != ErrorKind::NotFound
            {
                return Err(error);
            }
        }
        self.stop_seeding(job_id, id, seeding.hold, step).await;
        Ok(())
    }

    /// Whether the client saves the Partial cross-seed `id` where it was told to.
    async fn is_in_own_folder(
        &self,
        client: &dyn DownloadClient,
        id: &ClientDownloadId,
    ) -> Result<bool, OperationError> {
        match self.seed_folder_of(id).await? {
            Some((_, folder)) => self.is_only_in(client, id, &folder).await,
            None => Ok(false),
        }
    }

    /// Whether the client has every file of the Partial cross-seed `id` elsewhere.
    async fn has_left_own_folder(
        &self,
        client: &dyn DownloadClient,
        id: &ClientDownloadId,
    ) -> Result<bool, OperationError> {
        let Some((_, folder)) = self.seed_folder_of(id).await? else {
            return Ok(false);
        };
        let files = self.client_files(client, id).await?;
        Ok(files.is_some_and(|files| folder.is_left_by(&files)))
    }

    /// Its check ended, and it goes on to `stand`.
    async fn checked(
        &self,
        seeding: &Seeding,
        stand: (CrossSeed, i64),
        step: Option<NewStepResult>,
    ) -> Result<(), OperationError> {
        let job_id = seeding.job_id.clone();
        let (job, download) = (job_id.clone(), seeding.client_download_id.clone());
        (self.inner.store)
            .call(move |c| goes_on(c, &job, &download, stand, step.as_ref()))
            .await?;
        self.inner.bus.nudge(Nudge::Job { job_id });
        Ok(())
    }

    /// Goes on with those whose files are read, then looks at the next ones until one's files are.
    async fn next_cross_seed(
        &self,
        client: &dyn DownloadClient,
        now: i64,
        in_line: bool,
    ) -> Result<(), StoreError> {
        let waiting = self.inner.store.call(|c| waiting(c)).await?;
        self.inner.cross_seed_links.retain(|(job_id, release_id)| {
            (waiting.iter())
                .any(|next| next.job_id == *job_id && next.candidate.release.id == *release_id)
        });
        let mut held = self.inner.comparing.lock().await;
        let limits = self.inner.security.get();
        let mut went_on = Vec::new();
        for comparing in std::mem::take(&mut *held) {
            // Its Job let go of the files meanwhile, or its Tracker was switched off.
            let to = (self.inner.plugins.cross_seeding)(&comparing.release.tracker_id);
            let on = comparing.is_taken(to, &limits);
            let Some(next) = (waiting.iter()).find(|next| on && next.is(&comparing)) else {
                comparing.stop.store(true, Ordering::Relaxed);
                continue;
            };
            went_on.push((&next.job_id, &next.candidate.release.id));
            held.extend(self.compared(client, comparing, next, now, in_line).await?);
        }
        let still_refused = (waiting.iter()).any(|next| next.candidate.client_refused) && {
            let refuses = client.refuses_partial().await;
            self.client_said(&refuses).await;
            !matches!(refuses, Ok(None))
        };
        // The Trackers that did not answer: a call can take 30 seconds, so none is asked twice.
        let mut silent = HashSet::new();
        // One link at each Tracker, so a silent one is known before the next.
        let mut asking = HashSet::new();
        for next in &waiting {
            let reading = |held: &[Comparing]| {
                (held.iter()).any(|comparing| matches!(comparing.held, Held::Reading(_)))
            };
            if reading(&held) || self.adds_refused(now).await {
                return Ok(());
            }
            let id = (&next.job_id, &next.candidate.release.id);
            let refused = still_refused && next.candidate.client_refused;
            if refused || next.candidate.not_before > now || went_on.contains(&id) {
                continue;
            }
            let tracker = &next.candidate.release.tracker_id;
            if silent.contains(tracker) {
                let behind = Settled::Behind(now);
                self.settle_cross_seed(next, behind, None).await?;
                continue;
            }
            if asking.contains(tracker) {
                continue;
            }
            let (settled, step) = match self.look_at(client, next, now, in_line).await {
                Look::Asking => {
                    asking.insert(tracker);
                    continue;
                }
                Look::Reading(comparing) => {
                    if in_line {
                        held.extend(self.compared(client, *comparing, next, now, true).await?);
                    } else {
                        held.push(*comparing);
                    }
                    continue;
                }
                Look::ClientDown => return Ok(()),
                Look::Skipped => continue,
                Look::PutOff(reason) => {
                    silent.insert(tracker);
                    (Settled::PutOff(now), next.waiting(&reason))
                }
                Look::Unfit(unfit) => unfit.settled(next, now),
                Look::No(reason) => (Settled::Gone, reason.map(|reason| next.refused(reason))),
            };
            self.settle_cross_seed(next, settled, step).await?;
        }
        Ok(())
    }

    async fn settle_cross_seed(
        &self,
        next: &Next,
        settled: Settled,
        step: Option<NewStepResult>,
    ) -> Result<(), StoreError> {
        let (job_id, release_id) = (next.job_id.clone(), next.candidate.release.id.clone());
        (self.inner.store)
            .call(move |c| settle(c, (&job_id, &release_id), settled, step.as_ref()))
            .await?;
        self.inner.bus.nudge(Nudge::Job {
            job_id: next.job_id.clone(),
        });
        Ok(())
    }

    /// Fetches the candidate's torrent file beside the round and, once it is there, compares its
    /// list with the Job's own Download; where they are the same, starts reading the files.
    async fn look_at(
        &self,
        client: &dyn DownloadClient,
        next: &Next,
        now: i64,
        in_line: bool,
    ) -> Look {
        let release = &next.candidate.release;
        let tracker_id = &release.tracker_id;
        let tracker = (self.inner.plugins.trackers)().remove(tracker_id);
        let to = (self.inner.plugins.cross_seeding)(tracker_id);
        let Some((tracker, to)) = tracker.zip(to) else {
            return Look::No(None);
        };
        let key = (next.job_id.clone(), release.id.clone());
        let links = &self.inner.cross_seed_links;
        if !links.has(&key, &()) && self.turning_down_links(tracker_id).await {
            return Look::Skipped;
        }
        // Before the torrent file, which counts toward the Tracker's quota.
        let own = client.files(&next.own).await;
        self.client_said(&own).await;
        let own = match own {
            Ok(own) => own,
            Err(error) if error.kind == ErrorKind::Unavailable => return Look::ClientDown,
            // Gone from the client: its Job stops seeding this round.
            Err(error) if error.kind == ErrorKind::NotFound => return Look::No(None),
            Err(error) => return Look::Unfit(Unfit::ClientFailed(error.message)),
        };
        let asking = {
            let (engine, title_id, asked) = (self.clone(), next.title_id.clone(), release.clone());
            async move {
                let turn = engine.link_turn(Some(&title_id), &asked.tracker_id).await?;
                let fetched = tracker.fetch_link(&asked).await;
                drop(turn);
                engine.inner.wake.notify_one();
                Some(fetched)
            }
        };
        let torrent = match links.step(key, (), in_line, asking).await {
            None => return Look::Asking,
            Some(None) => return Look::Skipped,
            Some(Some(Ok(fetched))) => {
                self.tracker_worked(tracker_id, Worked::Link, now).await;
                match fetched {
                    FetchedLink::Torrent(torrent) => torrent,
                    FetchedLink::Magnet(_) => {
                        return Look::No(Some("a magnet names no files".into()));
                    }
                }
            }
            Some(Some(Err(error))) if error.kind == ErrorKind::Unavailable => {
                return Look::PutOff(error.message);
            }
            // A refusal too: a link days old says nothing of the Tracker's other links.
            Some(Some(Err(error))) => return Look::No(Some(error.message)),
        };
        let (limits, unchecked) = (self.inner.security.get(), self.allow_unchecked_files());
        // Hashing a torrent file and comparing its list is CPU work.
        let compared =
            bowerbird_core::blocking(move || paired(torrent, own, to, (&limits, unchecked))).await;
        let Paired {
            torrent,
            own,
            hashes,
            pieces,
            holds_program,
            same,
            mut partly,
        } = match compared {
            Ok(Ok(paired)) => paired,
            Ok(Err(look)) => return look,
            Err(error) => return Look::No(Some(error.message)),
        };
        if partly.is_ok() {
            let refuses = client.refuses_partial().await;
            self.client_said(&refuses).await;
            match refuses {
                Ok(None) => {}
                Ok(Some(why)) => {
                    let reason = format!("{FILES_DIFFER}, and {why}");
                    partly = Err(Unfit::ClientRefuses(reason));
                }
                Err(error) if error.kind == ErrorKind::Unavailable => return Look::ClientDown,
                Err(error) => partly = Err(Unfit::ClientFailed(error.message)),
            }
        }
        let (files, partial, or_partial) = match (same, partly) {
            (Some(files), partly) => (files, None, partly),
            (None, Ok((files, partial))) => (
                files,
                Some(partial),
                Err(Unfit::Files(FILES_DIFFER.to_owned())),
            ),
            (None, Err(unfit)) => return Look::Unfit(unfit),
        };
        let (files, pieces) = (Arc::new(files), Arc::new(pieces));
        let stop = Arc::new(AtomicBool::new(false));
        let reading = self.read_held(&pieces, &files, &stop);
        Look::Reading(Box::new(Comparing {
            job_id: next.job_id.clone(),
            release: release.clone(),
            torrent,
            hashes,
            files,
            partial,
            or_partial,
            holds_program,
            pieces,
            own,
            stop,
            held: Held::Reading(reading),
        }))
    }

    fn read_held(
        &self,
        pieces: &Arc<TorrentPieces>,
        files: &Arc<Vec<PieceFile>>,
        stop: &Arc<AtomicBool>,
    ) -> tokio::task::JoinHandle<std::io::Result<bool>> {
        let wakes = self.clone();
        let (pieces, files, stop) = (Arc::clone(pieces), Arc::clone(files), Arc::clone(stop));
        tokio::task::spawn_blocking(move || {
            let held = pieces.held_by(&files, &stop);
            wakes.inner.wake.notify_one();
            held
        })
    }

    /// Whether the client has the torrent for something else: as a Job's Download, or given it by
    /// hand. One over the files of `comparing` that no Job holds is an add a restart cut short: it
    /// is added again, which finds it there. A Partial one cut short was taken out before this
    /// ([`Engine::clear_seed_folders`]).
    async fn in_client_already(
        &self,
        client: &dyn DownloadClient,
        comparing: &Comparing,
    ) -> Result<bool, OperationError> {
        let listed = client.downloads(&partial::ids_of(&comparing.hashes)).await;
        self.client_said(&listed).await;
        let Some(download) = listed?.into_iter().next() else {
            return Ok(false);
        };
        if comparing.partial.is_some() {
            return Ok(true);
        }
        let id = download.client_download_id.clone();
        let held = (self.inner.store)
            .call(move |c| job::download_holders(c, &id))
            .await?;
        if !held.is_empty() {
            return Ok(true);
        }
        let theirs = client.files(&download.client_download_id).await;
        self.client_said(&theirs).await;
        let theirs = theirs?.files;
        let files = &comparing.files;
        let is_ours = |file: &DownloadFile| {
            (files.iter())
                .any(|own| own.held.as_ref() == Some(&file.path) && own.bytes == file.bytes)
        };
        Ok(theirs.len() != files.len() || !theirs.iter().all(is_ours))
    }

    /// What is left of `comparing`: itself while it reads or waits for the client.
    async fn compared(
        &self,
        client: &dyn DownloadClient,
        mut comparing: Comparing,
        next: &Next,
        now: i64,
        in_line: bool,
    ) -> Result<Option<Comparing>, StoreError> {
        let whole = match &mut comparing.held {
            Held::Whole => true,
            Held::Reading(reading) if !in_line && !reading.is_finished() => {
                return Ok(Some(comparing));
            }
            Held::Reading(reading) => match reading.await {
                Ok(Ok(whole)) => whole,
                Ok(Err(error)) => {
                    tracing::warn!(job_id = %comparing.job_id, %error, "reading files to cross-seed");
                    false
                }
                Err(error) => {
                    tracing::error!(job_id = %comparing.job_id, %error, "reading files to cross-seed");
                    false
                }
            },
        };
        if !whole {
            let or_partial = Err(Unfit::Files(FILES_DIFFER.to_owned()));
            let (files, partial) = match std::mem::replace(&mut comparing.or_partial, or_partial) {
                Ok(partly) => partly,
                Err(unfit) => {
                    let (settled, step) = unfit.settled(next, now);
                    self.settle_cross_seed(next, settled, step).await?;
                    return Ok(None);
                }
            };
            comparing.files = Arc::new(files);
            comparing.partial = Some(partial);
            let reading = self.read_held(&comparing.pieces, &comparing.files, &comparing.stop);
            comparing.held = Held::Reading(reading);
            let compared = self.compared(client, comparing, next, now, in_line);
            return Box::pin(compared).await;
        }
        comparing.held = Held::Whole;
        if next.candidate.not_before > now || self.adds_refused(now).await {
            return Ok(Some(comparing));
        }
        let added = match self.in_client_already(client, &comparing).await {
            Ok(true) => {
                self.settle_cross_seed(next, Settled::Gone, None).await?;
                return Ok(None);
            }
            Ok(false) => {
                let folder = match self.folder_for(client, &comparing).await? {
                    SeedFolderMade::Made(folder) => folder,
                    SeedFolderMade::NotYet => return Ok(Some(comparing)),
                    SeedFolderMade::PutOff(reason) => {
                        let step = next.waiting(&reason);
                        self.settle_cross_seed(next, Settled::PutOff(now), step)
                            .await?;
                        return Ok(Some(comparing));
                    }
                    SeedFolderMade::No(reason) => {
                        let step = Some(next.refused(reason));
                        self.settle_cross_seed(next, Settled::Gone, step).await?;
                        return Ok(None);
                    }
                };
                let (release, torrent) = (&comparing.release, &comparing.torrent);
                let added = client.add_over_files(release, torrent, &folder).await;
                added.map(|id| (id, folder))
            }
            Err(error) if error.kind != ErrorKind::Unavailable => {
                let (settled, step) = Unfit::ClientFailed(error.message).settled(next, now);
                self.settle_cross_seed(next, settled, step).await?;
                return Ok(Some(comparing));
            }
            Err(error) => Err(error),
        };
        let (settled, step) = match added {
            // It answers and did not take this one: that says nothing of a new download.
            Err(error)
                if error.kind == ErrorKind::Unavailable
                    && ClientState::of(&error) == ClientState::Error =>
            {
                (Settled::PutOff(now), next.waiting(&error.message))
            }
            added => {
                let (id, folder) = added.map_or_else(
                    |error| (Err(error), None),
                    |(id, folder)| (Ok(id), Some(folder)),
                );
                self.client_added(&id, now).await;
                match id {
                    Ok(id) => {
                        let folder = folder.filter(|_| comparing.partial.is_some());
                        (Settled::Added(comparing.seeding_out(id, now), folder), None)
                    }
                    Err(error) if error.kind == ErrorKind::Unavailable => {
                        return Ok(Some(comparing));
                    }
                    Err(error) => (Settled::Gone, Some(next.refused(error.message))),
                }
            }
        };
        let waits = matches!(settled, Settled::PutOff(_));
        self.settle_cross_seed(next, settled, step).await?;
        Ok(waits.then_some(comparing))
    }

    /// Where the client saves it: the held files' folder, or a new one of its own for a Partial.
    async fn folder_for(
        &self,
        client: &dyn DownloadClient,
        comparing: &Comparing,
    ) -> Result<SeedFolderMade, StoreError> {
        let Some(partial) = &comparing.partial else {
            return Ok(SeedFolderMade::Made(comparing.own.save_path.clone()));
        };
        let from = (&comparing.own, &comparing.hashes);
        self.make_seed_folder(client, &comparing.job_id, from, (&comparing.files, partial))
            .await
    }
}
