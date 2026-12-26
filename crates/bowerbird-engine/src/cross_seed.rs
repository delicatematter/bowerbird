//! Cross-seeding (BEHAVIORS 5.51): once a Download's files are placed, the same Release on
//! another Tracker is added to the client over those files and seeds there too. Nothing is
//! downloaded and no search is made: the Releases come from what was already found.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bowerbird_core::id::{IndexerId, JobId, ReleaseId};
use bowerbird_core::plugin::{
    ClientDownload, ClientDownloadId, ClientState, DownloadClient, DownloadFile, DownloadFiles,
    DownloadState, FetchedLink, RemoveFiles, TorrentFile,
};
use bowerbird_core::store::StoreError;
use bowerbird_core::store::record;
use bowerbird_core::{
    ErrorKind, Nudge, OperationError, Release, TorrentHashes, TorrentPieces,
    unambiguous_torrent_files,
};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::engine::{Engine, RETRY_SECONDS};
use crate::feed::Worked;
use crate::job::{
    self, CROSS_SEED_STEP, JobRecord, NewStepResult, Seeding, SeedingOut, Stage, StepDetail,
    StepOutcome,
};
use crate::same_file::{plain, same_elsewhere};
use crate::{feed, last_search};

/// Where a cross-seed stands in the client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CrossSeed {
    /// Stopped while the client checks its files.
    Checking,
    /// The same once more: its first check ended short, as when the client was restarted in it.
    CheckingAgain,
    Seeding,
}

impl CrossSeed {
    pub(crate) fn is_checked(self) -> bool {
        matches!(self, Self::Checking | Self::CheckingAgain)
    }
}

/// A Release to cross-seed from, waiting for its turn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct CrossSeedCandidate {
    /// Its link holds Secret markers, never a key.
    pub release: Release,
    /// Unix seconds: its Tracker did not answer or the client did not add it, so not before then.
    #[serde(default)]
    pub not_before: i64,
    /// Seconds of that wait. The next is twice as long, up to a day.
    #[serde(default)]
    pub waits: i64,
}

impl CrossSeedCandidate {
    fn put_off(&mut self, now: i64) {
        self.waits = (self.waits * 2).clamp(RETRY_SECONDS, LONGEST_WAIT);
        self.not_before = now.saturating_add(self.waits);
    }
}

const LONGEST_WAIT: i64 = 86_400;

/// One candidate's files read against its torrent, in a thread of their own. It keeps the torrent
/// file until the client took it, so waiting costs the Tracker no second call.
pub(crate) struct Comparing {
    job_id: JobId,
    release: Release,
    torrent: TorrentFile,
    hashes: TorrentHashes,
    files: Arc<Vec<DownloadFile>>,
    folder: PathBuf,
    /// Ends the reading.
    stop: Arc<AtomicBool>,
    held: Held,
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
            indexer_id: self.release.indexer_id.clone(),
            release_name: Some(self.release.name.clone()),
            since: now,
            removal_unanswered: false,
            unplaced: false,
            no_room: None,
            cross_seed: Some(CrossSeed::Checking),
        }
    }
}

/// What the Job says of its cross-seed on `indexer_id`.
fn said(
    stage: Stage,
    indexer_id: &IndexerId,
    release_name: Option<String>,
    outcome: StepOutcome,
    reason: impl Into<String>,
) -> NewStepResult {
    let mut step = NewStepResult::new(stage, CROSS_SEED_STEP, outcome, reason);
    step.release_name = release_name;
    step.detail = Some(Box::new(StepDetail::CrossSeeded {
        indexer_id: indexer_id.clone(),
    }));
    step
}

/// How long a stopped cross-seed may still show its state from before the check it was asked for.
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
            });
        }
    }
    candidates.len() > before
}

/// A placed Job's next candidate, with its own Download.
struct Next {
    job_id: JobId,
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
            indexer_id, name, ..
        } = &self.candidate.release;
        let rejected = StepOutcome::Rejected;
        let reason = format!("not added: {reason}");
        said(self.stage, indexer_id, Some(name.clone()), rejected, reason)
    }

    /// Said once, not at each try.
    fn waiting(&self, reason: &str) -> Option<NewStepResult> {
        let Release {
            indexer_id, name, ..
        } = &self.candidate.release;
        let reason = format!("waiting: {reason}");
        let name = Some(name.clone());
        (self.candidate.waits == 0)
            .then(|| said(self.stage, indexer_id, name, StepOutcome::Ok, reason))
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
            stage: record.stage,
            own: own.clone(),
            candidate,
        }));
    }
    next.sort_by_key(|next| next.candidate.waits);
    Ok(next)
}

/// The placed Jobs whose own Download still seeds, but those from before cross-seeding and those
/// of removed Titles.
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
    /// Never again; the Download it was added as, if it was.
    Gone(Option<SeedingOut>),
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
        Settled::Gone(added) => {
            if let Some(candidates) = &mut record.cross_seeds {
                candidates.retain(|candidate| candidate.release.id != *release_id);
            }
            record.seeding_out.extend(added);
        }
    }
    job::write(&transaction, &record)?;
    if let Some(step) = step {
        job::record_step(&transaction, job_id, step)?;
    }
    transaction.commit()?;
    Ok(())
}

/// The cross-seed `id`, still checked, goes on to `stand` from `now` on.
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
        if out.client_download_id == *id && out.cross_seed.is_some_and(CrossSeed::is_checked) {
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

/// The `listed` files of a torrent where `own` has them, in the torrent's order. `None` unless
/// both hold the very same names and sizes.
fn same_files(listed: Vec<DownloadFile>, own: &DownloadFiles) -> Option<Vec<DownloadFile>> {
    let on_disk: HashSet<(PathBuf, u64)> = (own.files.iter())
        .map(|file| (file.path.clone(), file.bytes))
        .collect();
    let files: Vec<DownloadFile> = (listed.into_iter())
        .map(|file| DownloadFile {
            path: own.save_path.join(file.path),
            bytes: file.bytes,
        })
        .collect();
    let named: HashSet<(PathBuf, u64)> = (files.iter())
        .map(|file| (file.path.clone(), file.bytes))
        .collect();
    (!files.is_empty() && named.len() == files.len() && named == on_disk).then_some(files)
}

/// What a look at one candidate came to.
enum Look {
    /// Its files are being read.
    Reading(Box<Comparing>),
    /// The client does not answer: every candidate waits.
    ClientDown,
    /// Its Tracker turns down links: not asked.
    Skipped,
    /// It waits, and why.
    PutOff(String),
    /// No cross-seed, and why, if a person is told.
    No(Option<String>),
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
            .filter(|release| (self.inner.plugins.cross_seeding)(&release.indexer_id))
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
        if let Err(error) = self.end_checks(client.as_ref(), now).await {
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
        checking.retain(|seeding| seeding.cross_seed.is_some_and(CrossSeed::is_checked));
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
    /// another Download seeds.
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
            let indexer_id = seeding.indexer_id.as_ref();
            indexer_id.map(|indexer_id| said(seeding.stage, indexer_id, name, outcome, reason))
        };
        // Gone from the client: someone removed it there.
        let Some(download) = download else {
            self.stop_seeding(job_id, id, seeding.hold, None).await;
            return Ok(());
        };
        let whole = download.progress >= 1.0;
        match download.state {
            DownloadState::Queued => return Ok(()),
            DownloadState::Paused | DownloadState::Error
                if !whole && now < seeding.since + CHECK_STARTS_WITHIN =>
            {
                return Ok(());
            }
            DownloadState::Completed if whole => {
                let begun = client.start(id).await;
                self.client_said(&begun).await;
                begun?;
                let step = step(StepOutcome::Ok, "seeding from the same files".into());
                return self.checked(seeding, (CrossSeed::Seeding, now), step).await;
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
        let removed = client.remove(id, RemoveFiles::Keep).await;
        self.client_said(&removed).await;
        if let Err(error) = removed
            && error.kind != ErrorKind::NotFound
        {
            return Err(error);
        }
        let percent = (f64::from(download.progress) * 100.0).floor();
        let step = step(
            StepOutcome::Rejected,
            format!("removed: the client found {percent}% of its files"),
        );
        self.stop_seeding(job_id, id, seeding.hold, step).await;
        Ok(())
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
        let mut held = self.inner.comparing.lock().await;
        let mut went_on = Vec::new();
        for comparing in std::mem::take(&mut *held) {
            // Its Job let go of the files meanwhile, or its Tracker was switched off.
            let on = (self.inner.plugins.cross_seeding)(&comparing.release.indexer_id);
            let Some(next) = (waiting.iter()).find(|next| on && next.is(&comparing)) else {
                comparing.stop.store(true, Ordering::Relaxed);
                continue;
            };
            went_on.push((&next.job_id, &next.candidate.release.id));
            held.extend(self.compared(client, comparing, next, now, in_line).await?);
        }
        // The Trackers that did not answer: a call can take 30 seconds, so none is asked twice.
        let mut silent = HashSet::new();
        for next in &waiting {
            let reading = |held: &[Comparing]| {
                (held.iter()).any(|comparing| matches!(comparing.held, Held::Reading(_)))
            };
            if reading(&held) || self.adds_refused(now).await {
                return Ok(());
            }
            let id = (&next.job_id, &next.candidate.release.id);
            if next.candidate.not_before > now || went_on.contains(&id) {
                continue;
            }
            let tracker = &next.candidate.release.indexer_id;
            if silent.contains(tracker) {
                let behind = Settled::Behind(now);
                self.settle_cross_seed(next, behind, None).await?;
                continue;
            }
            let (settled, step) = match self.look_at(client, next, now).await {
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
                Look::No(reason) => (
                    Settled::Gone(None),
                    reason.map(|reason| next.refused(reason)),
                ),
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

    /// Fetches the candidate's torrent file and compares its list with the Job's own Download;
    /// where they are the same, starts reading the files.
    async fn look_at(&self, client: &dyn DownloadClient, next: &Next, now: i64) -> Look {
        let release = &next.candidate.release;
        let indexer_id = &release.indexer_id;
        let indexer = (self.inner.plugins.indexers)().remove(indexer_id);
        let Some(indexer) = indexer.filter(|_| (self.inner.plugins.cross_seeding)(indexer_id))
        else {
            return Look::No(None);
        };
        if self.turning_down_links(indexer_id).await {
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
            Err(error) => return Look::No(Some(error.message)),
        };
        let torrent = match indexer.fetch_link(release).await {
            Ok(fetched) => {
                self.indexer_worked(indexer_id, Worked::Link, now).await;
                match fetched {
                    FetchedLink::Torrent(torrent) => torrent,
                    FetchedLink::Magnet(_) => {
                        return Look::No(Some("a magnet names no files".into()));
                    }
                }
            }
            Err(error) if error.kind == ErrorKind::Unavailable => {
                return Look::PutOff(error.message);
            }
            // A refusal too: a link days old says nothing of the Tracker's other links.
            Err(error) => return Look::No(Some(error.message)),
        };
        let Some(hashes) = TorrentHashes::of(&torrent.0) else {
            return Look::No(Some("the link is not a torrent file".into()));
        };
        let listed = unambiguous_torrent_files(&torrent.0);
        let (Some(listed), Some(pieces)) = (listed, TorrentPieces::of(&torrent.0)) else {
            return Look::No(Some("its torrent file cannot be compared".into()));
        };
        let Some(files) = same_files(listed, &own) else {
            return Look::No(Some("its files differ".into()));
        };
        let files = Arc::new(files);
        let wakes = self.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let (stopped, read) = (Arc::clone(&stop), Arc::clone(&files));
        let reading = tokio::task::spawn_blocking(move || {
            let held = pieces.held_by(&read, &stopped);
            wakes.inner.wake.notify_one();
            held
        });
        Look::Reading(Box::new(Comparing {
            job_id: next.job_id.clone(),
            release: release.clone(),
            torrent,
            hashes,
            files,
            folder: own.save_path,
            stop,
            held: Held::Reading(reading),
        }))
    }

    /// Whether the client has the torrent for something else: as a Job's Download, or given it by
    /// hand. One over these `files` that no Job holds is an add a restart cut short: it is added
    /// again, which finds it there.
    async fn in_client_already(
        &self,
        client: &dyn DownloadClient,
        hashes: &TorrentHashes,
        files: &[DownloadFile],
    ) -> Result<bool, OperationError> {
        let ids: Vec<ClientDownloadId> = match hashes {
            TorrentHashes::V1(hash) | TorrentHashes::V2(hash) => vec![hash],
            TorrentHashes::Hybrid { v1, v2 } => vec![v1, v2],
        }
        .into_iter()
        .map(|hash| ClientDownloadId::new(hash.as_str()))
        .collect();
        let listed = client.downloads(&ids).await;
        self.client_said(&listed).await;
        let Some(download) = listed?.into_iter().next() else {
            return Ok(false);
        };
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
        Ok(theirs.len() != files.len() || !theirs.iter().all(|file| files.contains(file)))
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
            let step = next.refused("its files differ".into());
            self.settle_cross_seed(next, Settled::Gone(None), Some(step))
                .await?;
            return Ok(None);
        }
        comparing.held = Held::Whole;
        if next.candidate.not_before > now || self.adds_refused(now).await {
            return Ok(Some(comparing));
        }
        let added = match self
            .in_client_already(client, &comparing.hashes, &comparing.files)
            .await
        {
            Ok(false) => {
                (client.add_over_files(&comparing.release, &comparing.torrent, &comparing.folder))
                    .await
            }
            Ok(true) => {
                self.settle_cross_seed(next, Settled::Gone(None), None)
                    .await?;
                return Ok(None);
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
                self.client_added(&added, now).await;
                match added {
                    Ok(id) => (Settled::Gone(Some(comparing.seeding_out(id, now))), None),
                    Err(error) if error.kind == ErrorKind::Unavailable => {
                        return Ok(Some(comparing));
                    }
                    Err(error) => (Settled::Gone(None), Some(next.refused(error.message))),
                }
            }
        };
        let waits = matches!(settled, Settled::PutOff(_));
        self.settle_cross_seed(next, settled, step).await?;
        Ok(waits.then_some(comparing))
    }
}
