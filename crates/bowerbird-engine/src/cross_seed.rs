//! Cross-seeding (BEHAVIORS 5.51): once a Download's files are placed, the same Release on
//! another Tracker is added to the client over those files and seeds there too. Nothing is
//! downloaded and no search is made: the Releases come from what was already found.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bowerbird_core::id::{IndexerId, JobId, ReleaseId};
use bowerbird_core::plugin::{
    ClientDownload, ClientDownloadId, DownloadClient, DownloadFile, DownloadFiles, DownloadState,
    FailingCause, FetchedLink, RemoveFiles, TorrentFile,
};
use bowerbird_core::store::StoreError;
use bowerbird_core::store::record;
use bowerbird_core::{
    ErrorKind, Nudge, OperationError, Release, TorrentHashes, TorrentPieces, torrent_files,
};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::engine::{Engine, RETRY_SECONDS};
use crate::feed::Worked;
use crate::job::{
    self, CROSS_SEED_STEP, JobRecord, NewStepResult, Seeding, SeedingOut, Stage, StepDetail,
    StepOutcome,
};
use crate::last_search::{self, FRESH_FOR};
use crate::same_file::same_elsewhere;

/// Where a cross-seed stands in the client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CrossSeed {
    /// Stopped while the client checks its files.
    Checking,
    Seeding,
}

/// A Release to cross-seed from, waiting for its turn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct CrossSeedCandidate {
    /// Its link holds Secret markers, never a key.
    pub release: Release,
    /// Unix seconds: given up then, its link too old to trust.
    pub until: i64,
    /// Unix seconds: its Tracker did not answer, so not before then.
    #[serde(default)]
    pub not_before: i64,
}

/// One candidate's files read against its torrent, in a thread of their own.
pub(crate) struct Comparing {
    job_id: JobId,
    release: Release,
    torrent: TorrentFile,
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

/// How long after its add a stopped cross-seed may still show its state from before the check.
const CHECK_STARTS_WITHIN: i64 = 60;

/// Bounds what one Job stores; the same Release is rarely on more Trackers.
const MOST_CANDIDATES: usize = 20;

/// Adds to the Job, whose files were just placed, its Release on other Trackers as its search,
/// its Decide and the Feeds found it.
pub(crate) fn find(
    connection: &Connection,
    record: &mut JobRecord,
    now: i64,
) -> Result<(), StoreError> {
    let searches = last_search::of_title(connection, &record.title_id)?;
    let found = (searches.into_iter())
        .filter(|search| search.fresh(now))
        .flat_map(|search| search.releases)
        .chain(record.alternatives.clone());
    offer(record, found.collect::<Vec<_>>().iter(), now);
    Ok(())
}

/// Keeps those of `releases` that are the Job's own on another Tracker. Whether it kept any.
fn offer<'a>(
    record: &mut JobRecord,
    releases: impl Iterator<Item = &'a Release>,
    now: i64,
) -> bool {
    let Some(own) = &record.release else {
        return false;
    };
    let candidates = record.cross_seeds.get_or_insert_default();
    let before = candidates.len();
    for release in releases {
        if candidates.len() < MOST_CANDIDATES
            && same_elsewhere(own, release)
            && !(candidates.iter()).any(|known| known.release.id == release.id)
        {
            candidates.push(CrossSeedCandidate {
                release: release.clone(),
                until: now.saturating_add(FRESH_FOR),
                not_before: 0,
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
    release: Release,
}

impl Next {
    fn refused(&self, reason: String) -> NewStepResult {
        let Release {
            indexer_id, name, ..
        } = &self.release;
        let rejected = StepOutcome::Rejected;
        said(self.stage, indexer_id, Some(name.clone()), rejected, reason)
    }
}

/// The candidates whose turn it is, oldest Job first. Those past their time are dropped.
fn due(connection: &Connection, now: i64) -> Result<Vec<Next>, StoreError> {
    let mut next = Vec::new();
    for mut record in with_own_download(connection)? {
        let Some(own) = (record.client_download_id.clone())
            .filter(|_| record.seeding_since.is_some() && record.cross_seeds.is_some())
        else {
            continue;
        };
        let candidates = record.cross_seeds.get_or_insert_default();
        let before = candidates.len();
        candidates.retain(|candidate| candidate.until > now);
        next.extend(
            (candidates.iter())
                .filter(|candidate| candidate.not_before <= now)
                .map(|candidate| Next {
                    job_id: record.id.clone(),
                    stage: record.stage,
                    own: own.clone(),
                    release: candidate.release.clone(),
                }),
        );
        if candidates.len() < before {
            job::write(connection, &record)?;
        }
    }
    Ok(next)
}

/// The Jobs with a Download of their own in the client, downloading or seeding.
fn with_own_download(connection: &Connection) -> Result<Vec<JobRecord>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT id, body FROM job WHERE json_extract(body, '$.client_download_id') IS NOT NULL
             AND (json_extract(body, '$.state') = 'running'
                 OR (json_extract(body, '$.seeding_since') IS NOT NULL
                     AND json_extract(body, '$.cross_seeds') IS NOT NULL))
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

/// Changes the Job's candidate `release_id`: put off until `not_before`, or without one gone,
/// its `added` Download seeding out from now on, `step` saying how it ended.
fn settle(
    connection: &mut Connection,
    (job_id, release_id): (&JobId, &ReleaseId),
    not_before: Option<i64>,
    added: Option<SeedingOut>,
    step: Option<&NewStepResult>,
) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    let mut record = job::read(&transaction, job_id)?;
    if let Some(candidates) = &mut record.cross_seeds {
        match not_before {
            Some(at) => (candidates.iter_mut())
                .filter(|candidate| candidate.release.id == *release_id)
                .for_each(|candidate| candidate.not_before = at),
            None => candidates.retain(|candidate| candidate.release.id != *release_id),
        }
    }
    record.seeding_out.extend(added);
    job::write(&transaction, &record)?;
    if let Some(step) = step {
        job::record_step(&transaction, job_id, step)?;
    }
    transaction.commit()?;
    Ok(())
}

/// The cross-seed `id` seeds from `now` on.
fn started(
    connection: &mut Connection,
    job_id: &JobId,
    id: &ClientDownloadId,
    now: i64,
    step: Option<&NewStepResult>,
) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    let mut record = job::read(&transaction, job_id)?;
    for out in &mut record.seeding_out {
        if out.client_download_id == *id && out.cross_seed == Some(CrossSeed::Checking) {
            out.cross_seed = Some(CrossSeed::Seeding);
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

/// `torrent`'s files where `own` has them, in the torrent's order. `None` unless both hold the
/// very same names and sizes.
fn same_files(torrent: &TorrentFile, own: &DownloadFiles) -> Option<Vec<DownloadFile>> {
    let listed = torrent_files(&torrent.0)?;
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
    Reading,
    /// The client does not answer: every candidate waits.
    ClientDown,
    /// It waits, until then where the time is known.
    Waits(Option<i64>),
    /// No cross-seed, and why, if a person is told.
    No(Option<String>),
}

impl Engine {
    /// Keeps the Feeds' new Releases that a Job downloads or seeds from another Tracker, for a
    /// Tracker that is cross-seeded to.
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
                for mut record in with_own_download(&transaction)? {
                    if offer(&mut record, wanted.iter(), now) {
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
        checking.retain(|seeding| seeding.cross_seed == Some(CrossSeed::Checking));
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

    /// Whole, it is started. Short of a piece it is removed, its files kept: started, it would
    /// download into files another Download seeds.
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
            DownloadState::Paused if !whole && now < seeding.since + CHECK_STARTS_WITHIN => {
                return Ok(());
            }
            DownloadState::Completed if whole => {
                let begun = client.start(id).await;
                self.client_said(&begun).await;
                begun?;
                let step = step(StepOutcome::Ok, "seeding from the same files".into());
                let (job, download) = (job_id.clone(), id.clone());
                (self.inner.store)
                    .call(move |c| started(c, &job, &download, now, step.as_ref()))
                    .await?;
                self.inner.bus.nudge(Nudge::Job {
                    job_id: job_id.clone(),
                });
                return Ok(());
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
            format!("the client found {percent}% of its files"),
        );
        self.stop_seeding(job_id, id, seeding.hold, step).await;
        Ok(())
    }

    async fn next_cross_seed(
        &self,
        client: &dyn DownloadClient,
        now: i64,
        in_line: bool,
    ) -> Result<(), StoreError> {
        let due = self.inner.store.call(move |c| due(c, now)).await?;
        let mut slot = self.inner.comparing.lock().await;
        if let Some(comparing) = slot.take() {
            // Its Job let go of the files meanwhile, or its Tracker was switched off.
            let on = (self.inner.plugins.cross_seeding)(&comparing.release.indexer_id);
            let still = (due.iter()).find(|next| {
                on && next.job_id == comparing.job_id && next.release.id == comparing.release.id
            });
            if let Some(Next { stage, .. }) = still {
                *slot = (self.compared(client, (comparing, *stage), now, in_line)).await?;
                return Ok(());
            }
            if let Held::Reading(_) = comparing.held {
                comparing.stop.store(true, Ordering::Relaxed);
            }
        }
        for next in due {
            if self.client_refusing_adds(now).await {
                return Ok(());
            }
            let look = self.look_at(client, &next, now, &mut slot).await;
            let (not_before, step) = match look {
                Look::Reading => {
                    if in_line && let Some(comparing) = slot.take() {
                        *slot = (self.compared(client, (comparing, next.stage), now, true)).await?;
                    }
                    return Ok(());
                }
                Look::ClientDown => return Ok(()),
                Look::Waits(None) => continue,
                Look::Waits(at) => (at, None),
                Look::No(reason) => {
                    let step = reason.map(|reason| next.refused(reason));
                    (None, step)
                }
            };
            let (job_id, release_id) = (next.job_id.clone(), next.release.id);
            (self.inner.store)
                .call(move |c| settle(c, (&job_id, &release_id), not_before, None, step.as_ref()))
                .await?;
            self.inner.bus.nudge(Nudge::Job {
                job_id: next.job_id,
            });
        }
        Ok(())
    }

    /// Fetches the candidate's torrent file and compares its list with the Job's own Download;
    /// where they are the same, starts reading the files into `slot`.
    async fn look_at(
        &self,
        client: &dyn DownloadClient,
        next: &Next,
        now: i64,
        slot: &mut Option<Comparing>,
    ) -> Look {
        let release = &next.release;
        let indexer_id = &release.indexer_id;
        let indexer = (self.inner.plugins.indexers)().remove(indexer_id);
        let Some(indexer) = indexer.filter(|_| (self.inner.plugins.cross_seeding)(indexer_id))
        else {
            return Look::No(None);
        };
        if self.turning_down_links(indexer_id).await {
            return Look::Waits(None);
        }
        // Before the torrent file, which counts toward the Tracker's quota.
        let own = client.files(&next.own).await;
        self.client_said(&own).await;
        let own = match own {
            Ok(own) => own,
            Err(error) if error.kind == ErrorKind::Unavailable => return Look::ClientDown,
            Err(_) => return Look::No(None),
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
            Err(error) if error.kind == ErrorKind::Forbidden => {
                self.indexer_failed(indexer_id, FailingCause::LinkRefused, error.message)
                    .await;
                return Look::Waits(None);
            }
            Err(error) if error.kind == ErrorKind::Unavailable => {
                tracing::debug!(%indexer_id, %error, "fetching a cross-seed's torrent file; retrying");
                return Look::Waits(Some(now.saturating_add(RETRY_SECONDS)));
            }
            Err(error) => return Look::No(Some(error.message)),
        };
        let Some(hashes) = TorrentHashes::of(&torrent.0) else {
            return Look::No(Some("the link is not a torrent file".into()));
        };
        let Some(files) = same_files(&torrent, &own) else {
            return Look::No(Some("its files differ".into()));
        };
        let Some(pieces) = TorrentPieces::of(&torrent.0) else {
            return Look::No(Some("its torrent file cannot be compared".into()));
        };
        match self.in_client_already(client, &hashes, &files).await {
            Ok(false) => {}
            Ok(true) => return Look::No(None),
            Err(error) => {
                tracing::debug!(%error, "asking the client for a cross-seed; retrying");
                // Asking again fetches the torrent file again.
                return Look::Waits(Some(now.saturating_add(RETRY_SECONDS)));
            }
        }
        let wakes = self.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let reading = tokio::task::spawn_blocking(move || {
            let held = pieces.held_by(&files, &stopped);
            wakes.inner.wake.notify_one();
            held
        });
        *slot = Some(Comparing {
            job_id: next.job_id.clone(),
            release: release.clone(),
            torrent,
            folder: own.save_path,
            stop,
            held: Held::Reading(reading),
        });
        Look::Reading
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

    /// What is left of `comparing`: itself while it reads or the client takes no add.
    async fn compared(
        &self,
        client: &dyn DownloadClient,
        (mut comparing, stage): (Comparing, Stage),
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
        let release = &comparing.release;
        let refused = |reason: &str| {
            let name = Some(release.name.clone());
            let rejected = StepOutcome::Rejected;
            (
                None,
                Some(said(stage, &release.indexer_id, name, rejected, reason)),
            )
        };
        let (added, step) = if whole {
            // It keeps the torrent file, so waiting costs the Tracker no second call.
            comparing.held = Held::Whole;
            if self.client_refusing_adds(now).await {
                return Ok(Some(comparing));
            }
            let added = (client)
                .add_over_files(&comparing.release, &comparing.torrent, &comparing.folder)
                .await;
            self.client_added(&added, now).await;
            match added {
                Ok(id) => {
                    let out = SeedingOut {
                        client_download_id: id,
                        indexer_id: comparing.release.indexer_id.clone(),
                        release_name: Some(comparing.release.name.clone()),
                        since: now,
                        removal_unanswered: false,
                        unplaced: false,
                        no_room: None,
                        cross_seed: Some(CrossSeed::Checking),
                    };
                    (Some(out), None)
                }
                Err(error) if error.kind == ErrorKind::Unavailable => {
                    return Ok(Some(comparing));
                }
                Err(error) => refused(&error.message),
            }
        } else {
            refused("its files differ")
        };
        let job_id = comparing.job_id.clone();
        let release_id = comparing.release.id.clone();
        (self.inner.store)
            .call(move |c| settle(c, (&job_id, &release_id), None, added, step.as_ref()))
            .await?;
        self.inner.bus.nudge(Nudge::Job {
            job_id: comparing.job_id,
        });
        Ok(None)
    }

    /// Why the Download's files stay when it goes: another in the client's category has one of
    /// them, as a cross-seed has every one. The last of them takes the files with it.
    pub(crate) async fn shared_files(
        &self,
        client: &dyn DownloadClient,
        id: &ClientDownloadId,
        files: &[DownloadFile],
    ) -> Result<Option<String>, OperationError> {
        let listed = client.list().await;
        self.client_said(&listed).await;
        let listed = listed?;
        let own = (listed.iter())
            .find(|download| download.client_download_id == *id)
            .and_then(|download| download.figures.total_bytes);
        for other in &listed {
            let other_bytes = other.figures.total_bytes;
            // Two torrents over one set of files are the same size.
            let differs = own
                .zip(other_bytes)
                .is_some_and(|(own, other)| own != other);
            if other.client_download_id == *id || differs {
                continue;
            }
            let theirs = match client.files(&other.client_download_id).await {
                Ok(theirs) => theirs.files,
                Err(error) if error.kind == ErrorKind::Unavailable => return Err(error),
                Err(error) if error.kind == ErrorKind::NotFound => continue,
                Err(error) => {
                    return Ok(Some(format!(
                        "where those of {} are is unknown: {}",
                        other.name, error.message
                    )));
                }
            };
            if (theirs.iter()).any(|file| files.iter().any(|own| own.path == file.path)) {
                return Ok(Some("another download seeds from them".into()));
            }
        }
        Ok(None)
    }
}
