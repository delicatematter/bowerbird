//! Whether a Release is the file already held (BEHAVIORS 2.21), asked before any score.

use std::collections::HashMap;

use bowerbird_core::id::{PartId, ReleaseId, TitleId, TrackerId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile, FetchedLink, TrackerProtocol};
use bowerbird_core::store::StoreError;
use bowerbird_core::{
    HdrFrom, InfoHash, Languages, ParsedRelease, Part, PartState, Quality, Release, Title,
    torrent_files,
};
use bowerbird_library::is_main_video;
use bowerbird_library::media_file::{self, MediaFile, RecognizedBy};
use rusqlite::{Connection, OptionalExtension};

use crate::decide::{Held, Judged, Wanted};
use crate::engine::{Engine, ended, judged_step, unskipped};
use crate::job::{Alternatives, Job, JobState, NewStepResult, Stage, StepOutcome, Transition};

/// The Release a file is from: the one a Job placed, or the one an adopted file was recognized as.
#[derive(Debug, Clone)]
pub(crate) struct PlacedFrom {
    pub name: String,
    pub tracker_id: Option<TrackerId>,
    pub site_id: Option<String>,
    pub info_hash: Option<InfoHash>,
    /// `None` for an adopted file, and when its Tracker gave no size.
    pub bytes: Option<u64>,
}

impl PlacedFrom {
    pub fn of(file: &MediaFile) -> Option<Self> {
        Some(Self {
            name: file.release_name.clone()?,
            tracker_id: file.tracker_id.clone(),
            site_id: file.site_id.clone(),
            info_hash: file.info_hash.clone(),
            bytes: file.release_bytes,
        })
    }

    /// The Release an adopted file was recognized as.
    pub fn recognized(file: &MediaFile) -> Option<Self> {
        let known = file.recognized.as_ref()?;
        Some(Self {
            name: known.release_name.clone(),
            tracker_id: known.tracker_id.clone(),
            site_id: known.site_id.clone(),
            info_hash: known.info_hash.clone(),
            bytes: None,
        })
    }

    /// As [`Self::of`], or the Release of the file that was at its path before its size changed.
    pub(crate) fn of_path(file: &MediaFile) -> Option<Self> {
        Self::of(file).or_else(|| {
            let before = file.placed_before.clone()?;
            Some(Self {
                name: before.release_name,
                tracker_id: before.tracker_id,
                site_id: before.site_id,
                info_hash: before.info_hash,
                bytes: before.release_bytes,
            })
        })
    }

    /// `release`, whose Download the client has as `id`: a torrent client's id is the hash.
    pub(crate) fn in_client((id, release): (ClientDownloadId, Release)) -> Self {
        Self {
            info_hash: (release.info_hash).or_else(|| id.as_str().parse().ok()),
            name: release.name,
            tracker_id: Some(release.tracker_id),
            site_id: release.site_id,
            bytes: release.bytes,
        }
    }

    /// The very torrent: by hash, or by its Tracker's id for it. By its Tracker's name for it
    /// only while no listed size differs: the same name at another size is a new encode.
    pub(crate) fn is(&self, release: &Release) -> bool {
        let hashed = self.info_hash.is_some() && self.info_hash == release.info_hash;
        hashed
            || (self.tracker_id.as_ref() == Some(&release.tracker_id)
                && match (&self.site_id, &release.site_id) {
                    (Some(kept), Some(listed)) => kept == listed,
                    _ => {
                        (self.bytes.zip(release.bytes)).is_none_or(|(kept, listed)| kept == listed)
                            && self.name.eq_ignore_ascii_case(&release.name)
                    }
                })
    }
}

/// What told that a Release is the file held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HeldAs {
    /// The record of the Release the file was placed from.
    Kept,
    /// The file's length, of an adopted file.
    Recognized(RecognizedBy),
    /// Its size and facts allow it, and its file list is not known.
    Maybe,
}

#[derive(Debug, Clone, Default)]
/// Of a Release's Parts, those whose file it is, or may be.
pub(crate) struct SameParts {
    found: Vec<(PartId, HeldAs)>,
    /// How many Parts it holds.
    held: usize,
}

impl SameParts {
    pub fn of(&self, part_id: &PartId) -> Option<HeldAs> {
        let found = self.found.iter().find(|(id, _)| id == part_id);
        found.map(|(_, held_as)| *held_as)
    }

    /// When it is every Part: `Maybe` as soon as one is.
    pub fn whole(&self) -> Option<HeldAs> {
        let (_, first) = self
            .found
            .first()
            .filter(|_| self.found.len() == self.held)?;
        let maybe = (self.found.iter()).find(|(_, held_as)| *held_as == HeldAs::Maybe);
        Some(maybe.map_or(*first, |(_, maybe)| *maybe))
    }
}

/// How far a listed size may be from the file's: a listing counts the extras beside the video.
const NEAR_PER_MILLE: u64 = 1;
/// The same under one Release name, where a Tracker may list three digits only (`1.05 GiB`).
const ROUNDED_PER_MILLE: u64 = 5;
/// The same on another Tracker under the very same name: one packs the film with its sample,
/// another without, or in archives.
const REPACKED_PER_MILLE: u64 = 40;

/// `measured` is every Part `release` holds, `held` those the Job may take; `named` what its
/// Tracker lists it as.
pub(crate) fn parts(
    wanted: &Wanted<'_>,
    held: &[PartId],
    measured: &[PartId],
    (release, named): (&Release, &ParsedRelease),
    parse: impl Fn(&str) -> ParsedRelease,
) -> SameParts {
    let on_disk_bytes: Option<u64> = (measured.iter())
        .map(|part_id| wanted.on_disk.get(part_id)?.quality.size)
        .sum();
    let near = |bytes: Option<u64>, per_mille: u64| near(bytes, release.bytes, per_mille);
    // A file of several episodes is shared out among them, a byte lost to each at most.
    let exact = (on_disk_bytes.zip(release.bytes))
        .is_some_and(|(held, listed)| held.abs_diff(listed) < measured.len() as u64);
    let videos: Option<Vec<u64>> = (wanted.file_lists.get(&release.id)).map(|files| {
        (files.iter().filter(|file| is_main_video(&file.path)))
            .map(|file| file.bytes)
            .collect()
    });
    let listed_in = |file: &Held| {
        (videos.as_ref()).is_some_and(|videos| {
            videos.contains(&file.bytes)
                || videos.iter().copied().fold(0, u64::saturating_add) == file.bytes
        })
    };
    let same_name = |from: &PlacedFrom| {
        let bytes = from.bytes.or(on_disk_bytes);
        // A second upload of one name on one Tracker may be a new encode.
        let elsewhere = (from.tracker_id.as_ref()).is_some_and(|id| *id != release.tracker_id);
        (near(bytes, ROUNDED_PER_MILLE) && same_release(&parse(&from.name), &parse(&release.name)))
            || (elsewhere
                && near(bytes, REPACKED_PER_MILLE)
                && plain(&from.name) == plain(&release.name))
    };
    let held_as = |file: &Held| match &file.placed_from {
        Some(from) => {
            (from.is(release) || listed_in(file) || same_name(from)).then_some(HeldAs::Kept)
        }
        None if listed_in(file) => Some(HeldAs::Recognized(RecognizedBy::FileList)),
        // A magnet or archives: the list was read and has no video to measure by.
        None if videos.as_ref().is_some_and(Vec::is_empty)
            && (file.recognized_as.as_ref()).is_some_and(|from| {
                same_name(from) || (release.bytes.is_none() && from.is(release))
            }) =>
        {
            Some(HeldAs::Kept)
        }
        None if videos.as_ref().is_some_and(|videos| !videos.is_empty())
            || !near(on_disk_bytes, NEAR_PER_MILLE)
            || !agrees(file, named, wanted.languages) =>
        {
            None
        }
        None if exact => Some(HeldAs::Recognized(RecognizedBy::Size)),
        // A magnet, or a torrent of archives, tells nothing more: it is judged by its score.
        None if videos.is_some() => None,
        None => Some(HeldAs::Maybe),
    };
    let found = (held.iter())
        .filter_map(|part_id| {
            let same = match wanted.on_disk.get(part_id) {
                Some(file) => held_as(file)?,
                None => damaged(wanted, part_id, release).then_some(HeldAs::Kept)?,
            };
            Some((part_id.clone(), same))
        })
        .collect();
    SameParts {
        found,
        held: held.len(),
    }
}

/// Whether the Part's file is incomplete and came from `release`, whose Download the client
/// still has: it is not placed from it again (5.8).
fn damaged(wanted: &Wanted<'_>, part_id: &PartId, release: &Release) -> bool {
    (wanted.in_client.iter()).any(|from| from.is(release))
        && (wanted.incomplete.get(part_id))
            .and_then(|file| file.placed_from.as_ref())
            .is_some_and(|from| from.is(release))
}

/// Whether another Tracker lists `kept` as `listed`: the very same name at about its size.
pub(crate) fn same_elsewhere(kept: &Release, listed: &Release) -> bool {
    kept.tracker_id != listed.tracker_id
        && near(kept.bytes, listed.bytes, REPACKED_PER_MILLE)
        && plain(&kept.name) == plain(&listed.name)
}

fn near(held: Option<u64>, listed: Option<u64>, per_mille: u64) -> bool {
    (held.zip(listed))
        .is_some_and(|(held, listed)| held.abs_diff(listed) <= listed / 1000 * per_mille)
}

/// Trackers write dots, spaces and case their own way.
pub(crate) fn plain(text: &str) -> String {
    (text.chars().filter(|c| c.is_alphanumeric()))
        .flat_map(char::to_lowercase)
        .collect()
}

/// Two names of one Release, their words in any order.
fn same_release(kept: &ParsedRelease, listed: &ParsedRelease) -> bool {
    let read = |parsed: &ParsedRelease| ParsedRelease {
        titles: parsed.titles.iter().map(|title| plain(title)).collect(),
        edition: parsed.edition.as_deref().map(plain),
        group: parsed.group.as_deref().map(plain),
        episode_name: parsed.episode_name.as_deref().map(plain),
        ..parsed.clone()
    };
    read(kept) == read(listed)
}

/// Nothing the file is known to be contradicts what the Release's name states.
fn agrees(file: &Held, named: &ParsedRelease, languages: &Languages) -> bool {
    fn meets<T: PartialEq>(held: Option<T>, named: Option<T>) -> bool {
        held.is_none() || named.is_none() || held == named
    }
    let audio = languages.audio(&file.stated);
    let heard = file.stated.is_empty()
        || (languages.audio(&named.languages).iter()).any(|language| audio.contains(language));
    let named = &named.quality;
    // A name's HDR read from its source is a guess, and an unread file's is unknown.
    let hdr_known = !file.measured.hdr_unread && named.hdr_from != Some(HdrFrom::Source);
    meets(file.quality.resolution, named.resolution)
        && meets(file.quality.source, named.source)
        && heard
        && (!hdr_known || file.quality.hdr.is_some() == named.hdr.is_some())
}

/// What a Release's torrent holds, by the Release's id.
pub(crate) type FileLists = HashMap<ReleaseId, Vec<DownloadFile>>;

/// The lists read for the Title's Releases.
pub(crate) fn file_lists(
    connection: &Connection,
    title_id: &TitleId,
) -> Result<FileLists, StoreError> {
    let mut statement =
        connection.prepare("SELECT release_id, body FROM release_file_list WHERE title_id = ?1")?;
    let rows = statement.query_map([title_id], |row| {
        Ok((row.get::<_, ReleaseId>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut lists = FileLists::new();
    for row in rows {
        let (release_id, body) = row?;
        lists.insert(release_id, serde_json::from_str(&body)?);
    }
    Ok(lists)
}

/// The bytes `release` takes: by the list kept of its torrent, else as its Tracker listed them.
pub(crate) fn own_bytes(
    connection: &Connection,
    title_id: &TitleId,
    release: &Release,
) -> Result<Option<u64>, StoreError> {
    let kept: Option<String> = connection
        .query_row(
            "SELECT body FROM release_file_list WHERE title_id = ?1 AND release_id = ?2",
            (title_id, &release.id),
            |row| row.get(0),
        )
        .optional()?;
    let files: Vec<DownloadFile> = match kept {
        Some(body) => serde_json::from_str(&body)?,
        None => Vec::new(),
    };
    Ok(match files.is_empty() {
        true => release.bytes,
        false => Some(total(&files)),
    })
}

/// Sizes come from the torrent, so their sum may pass `u64::MAX`.
pub(crate) fn total(files: &[DownloadFile]) -> u64 {
    (files.iter()).fold(0, |sum, file| sum.saturating_add(file.bytes))
}

/// What a chosen Release's file list changes ([`Engine::judged_by_list`]).
pub(crate) enum ByList {
    /// It is the file held, or brings too little beside it: the Job searches again, and Decide
    /// then knows the list. Nothing is refused.
    NotTaken(Box<Transition>),
    /// It is taken for these of the Job's Parts only, with the step that says so.
    Takes(Vec<Part>, NewStepResult),
}

/// Whether one of a Job's Parts has a file to replace.
pub(crate) fn replaces(held: &[Part]) -> bool {
    (held.iter()).any(|part| part.state == PartState::Available)
}

impl Engine {
    /// Reads the file list of each of `releases` that may be an adopted file of `job_parts`, once
    /// ever: the torrent file is fetched and never added to a client. One that cannot be
    /// fetched now is asked again at the next search. The Trackers are asked side by side, and
    /// with a `line` each link waits its turn there.
    pub(crate) async fn read_file_lists(
        &self,
        title: &Title,
        parts: &[Part],
        job_parts: &[PartId],
        releases: Vec<Release>,
        line: Option<&TitleId>,
    ) {
        let adopted = {
            let ids: Vec<PartId> = parts.iter().map(|part| part.id.clone()).collect();
            let read = move |c: &mut Connection| {
                let mut adopted = false;
                for id in &ids {
                    let file = media_file::on_disk(c, id)?;
                    adopted |= file.is_some_and(|file| file.release_name.is_none());
                }
                Ok(adopted)
            };
            self.inner.store.call(read).await
        };
        if releases.is_empty() || title.profile_id.is_none() || !adopted.unwrap_or(false) {
            return;
        }
        let judged = match (self.judge_kept(title, parts, job_parts, None, releases)).await {
            Ok((judged, ..)) => judged,
            Err(error) => {
                tracing::warn!(title_id = %title.id, %error, "judging which releases may be a held file");
                return;
            }
        };
        let mut trackers = (self.inner.plugins.trackers)();
        trackers.retain(|_, tracker| tracker.used_for(title));
        let mut by_tracker: HashMap<&TrackerId, Vec<&Release>> = HashMap::new();
        for one in judged.iter().filter(|one| one.maybe_held()) {
            let of_one = by_tracker.entry(&one.release.tracker_id).or_default();
            of_one.push(&one.release);
        }
        let reading = (by_tracker.into_iter())
            .filter_map(|(id, releases)| Some((trackers.get(id)?, releases)))
            .map(|(tracker, releases)| async move {
                for release in releases {
                    self.fetch_file_list(title, release, tracker.as_ref(), line)
                        .await;
                }
            });
        futures::future::join_all(reading).await;
    }

    /// Fetches `release`'s torrent file and keeps its list; nothing is added to a client.
    /// Whether it is kept.
    async fn fetch_file_list(
        &self,
        title: &Title,
        release: &Release,
        tracker: &dyn TrackerProtocol,
        line: Option<&TitleId>,
    ) -> bool {
        let Some(fetched) = self.ask_link(line, tracker, release).await else {
            return false;
        };
        let files = match fetched {
            Ok(FetchedLink::Torrent(file)) => {
                bowerbird_core::blocking(move || torrent_files(&file.0).unwrap_or_default()).await
            }
            Ok(FetchedLink::Magnet(_)) => Ok(Vec::new()),
            Err(error) => Err(error),
        };
        let files = match files {
            Ok(files) => files,
            Err(error) => {
                tracing::warn!(tracker_id = %release.tracker_id, %error, "reading a torrent's file list");
                return false;
            }
        };
        self.keep_file_list(title, release, files).await
    }

    /// [`Engine::fetch_file_list`] for a Release about to be chosen over a file, unless its list
    /// was read before. Whether it was read now.
    pub(crate) async fn read_file_list_once(&self, title: &Title, release: &Release) -> bool {
        let (title_id, release_id) = (title.id.clone(), release.id.clone());
        let known = (self.inner.store)
            .call(move |c| Ok(file_lists(c, &title_id)?.contains_key(&release_id)))
            .await;
        let tracker = (self.inner.plugins.trackers)().remove(&release.tracker_id);
        match (known, tracker) {
            (Ok(false), Some(tracker)) => {
                self.fetch_file_list(title, release, tracker.as_ref(), Some(&title.id))
                    .await
            }
            _ => false,
        }
    }

    /// The Job's `release` judged again by its file list, just read: Decide chose it by name and
    /// size. `None` when no file held for the Job is in it, or a person picked it.
    pub(crate) async fn judged_by_list(
        &self,
        job: &Job,
        title: &Title,
        (parts, held): (&[Part], &[Part]),
        release: &Release,
    ) -> Option<ByList> {
        if job.picked || !replaces(held) {
            return None;
        }
        let wanted = unskipped(held.iter());
        let judged = self
            .judge_kept(title, parts, &wanted, None, vec![release.clone()])
            .await;
        let (judged, profile, _) = match judged {
            Ok(judged) => judged,
            Err(error) => {
                tracing::warn!(job_id = %job.id, %error, "judging a release by its file list");
                return None;
            }
        };
        let one = judged.into_iter().next()?;
        if one.same.found.is_empty() {
            return None;
        }
        let step = judged_step(&one, &profile);
        if one.outcome != StepOutcome::Accepted {
            tracing::debug!(job_id = %job.id, release = %release.name, "chosen, and is the file held");
            return Some(ByList::NotTaken(Box::new(Transition {
                parts: Some(wanted),
                alternatives: Alternatives::Set(Vec::new()),
                ..ended(
                    Stage::Search,
                    JobState::Running,
                    PartState::Searching,
                    vec![step],
                )
            })));
        }
        let takes: Vec<Part> = (held.iter())
            .filter(|part| one.held.contains(&part.id))
            .cloned()
            .collect();
        (!takes.is_empty() && takes.len() < wanted.len()).then_some(ByList::Takes(takes, step))
    }

    /// Keeps what `release`'s torrent holds, for every later look at the Title. Whether it is
    /// kept.
    pub(crate) async fn keep_file_list(
        &self,
        title: &Title,
        release: &Release,
        files: Vec<DownloadFile>,
    ) -> bool {
        let (title_id, release_id) = (title.id.clone(), release.id.clone());
        let write = move |c: &mut Connection| {
            c.execute(
                "INSERT OR REPLACE INTO release_file_list (title_id, release_id, body)
                 VALUES (?1, ?2, ?3)",
                (&title_id, &release_id, serde_json::to_string(&files)?),
            )?;
            Ok(())
        };
        let kept = self.inner.store.call(write).await;
        if let Err(error) = &kept {
            tracing::warn!(title_id = %title.id, %error, "keeping a torrent's file list");
        }
        kept.is_ok()
    }

    /// The list kept of `release`'s torrent, if one was read and names files. The outer `None`:
    /// the store did not answer, and the round tries again.
    pub(crate) async fn kept_file_list(
        &self,
        title: &Title,
        release: &Release,
    ) -> Option<Option<Vec<DownloadFile>>> {
        let (title_id, release_id) = (title.id.clone(), release.id.clone());
        match (self.inner.store)
            .call(move |c| Ok(file_lists(c, &title_id)?.remove(&release_id)))
            .await
        {
            Ok(files) => Some(files.filter(|files| !files.is_empty())),
            Err(error) => {
                tracing::error!(%error, "reading a torrent's kept file list; retrying");
                None
            }
        }
    }

    /// Records which Release each adopted file was recognized as among `judged`. Only for
    /// files that stay: one being replaced is judged as it was chosen over.
    pub(crate) async fn recognize(&self, judged: &[Judged]) {
        let found: Vec<(Vec<PartId>, Release, Quality, RecognizedBy)> = (judged.iter())
            .flat_map(|one| {
                (one.same.found.iter()).filter_map(|(part_id, held_as)| match held_as {
                    HeldAs::Recognized(by) => {
                        let part_ids = vec![part_id.clone()];
                        Some((part_ids, one.release.clone(), one.quality, *by))
                    }
                    HeldAs::Kept | HeldAs::Maybe => None,
                })
            })
            .collect();
        if found.is_empty() {
            return;
        }
        let written = (self.inner.store)
            .call(move |c| {
                for (part_ids, release, named, by) in &found {
                    media_file::recognize(c, part_ids, release, named, *by)?;
                }
                Ok(())
            })
            .await;
        if let Err(error) = written {
            tracing::warn!(%error, "recording the release a held file is");
        }
    }
}
