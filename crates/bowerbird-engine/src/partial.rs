//! Partial cross-seeding (BEHAVIORS 5.51): a Release with the same video and other small files.
//! The held videos are hard linked into a folder of the cross-seed's own, and the client downloads
//! the rest there. The one thing it writes into a held file is an edge piece, which spans one and a
//! file not held; every other piece is proved first. The folder is on its Job's record before it is
//! made, and [`Engine::clear_seed_folders`] alone deletes it (downloads.md).

use std::collections::HashSet;
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Component, Path, PathBuf};

use bowerbird_core::confined;
use bowerbird_core::id::JobId;
use bowerbird_core::plugin::{
    ClientDownloadId, DestinationPath, DownloadClient, DownloadClientKind, DownloadFile,
    DownloadFiles, PlacementMethod, RemoveFiles, SourcePath,
};
use bowerbird_core::store::{StoreError, record};
use bowerbird_core::{ErrorKind, OperationError, PieceFile, TorrentHashes, TorrentPieces};
use bowerbird_library::{archive, is_main_video, may_hold_media};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::engine::Engine;
use crate::job::{self, JobRecord};
use crate::own_folder;
use crate::security_settings::SecuritySettings;

/// In a download folder, holds each Partial cross-seed's own folder.
const SEED_FOLDERS: &str = ".bowerbird-seed";

pub(crate) const FILES_DIFFER: &str = "its files differ";
pub(crate) const NO_VIDEO: &str = "no video";
const CANNOT_LINK: &str = "its files differ and the held ones cannot be hard linked here";

/// The folder of one Partial cross-seed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SeedFolder {
    /// The download folder of the Job's own Download, which holds [`SEED_FOLDERS`]. That
    /// Download's own folder goes with it, and this one can stay.
    save_path: PathBuf,
    /// Every id its torrent can have in the client. The first is the folder's name.
    ids: (ClientDownloadId, Vec<ClientDownloadId>),
    /// The files of the Job's own Download: none is ever deleted for this one.
    held: Vec<PathBuf>,
    client: DownloadClientKind,
    client_address: String,
}

impl SeedFolder {
    fn of(own: &DownloadFiles, hashes: &TorrentHashes, client: &dyn DownloadClient) -> Self {
        Self {
            save_path: (own_folder::holder_of(&own.save_path).unwrap_or(&own.save_path)).to_owned(),
            ids: ids(hashes),
            held: own.files.iter().map(|file| file.path.clone()).collect(),
            client: client.kind(),
            client_address: client.address(),
        }
    }

    fn parent(&self) -> PathBuf {
        self.save_path.join(SEED_FOLDERS)
    }

    pub(crate) fn path(&self) -> PathBuf {
        self.parent().join(self.ids.0.as_str())
    }

    pub(crate) fn ids(&self) -> Vec<ClientDownloadId> {
        all(&self.ids)
    }

    /// The client knows its torrent by this one.
    pub(crate) fn known_as(&mut self, id: &ClientDownloadId) {
        if !self.ids().contains(id) {
            self.ids.1.push(id.clone());
        }
    }

    fn has(&self, path: &Path) -> bool {
        let plain = |part| matches!(part, Component::Normal(_));
        (path.strip_prefix(self.path())).is_ok_and(|rest| rest.components().all(plain))
    }

    /// The client has the torrent's `files`, and none of them in here.
    pub(crate) fn is_left_by(&self, files: &DownloadFiles) -> bool {
        !files.files.is_empty() && !files.files.iter().any(|file| self.has(&file.path))
    }

    /// What became of the torrent's `files`, which the client says are elsewhere.
    fn left(&self, files: &DownloadFiles) -> io::Result<Left> {
        let own = files_in(&self.path())?;
        let is_held = |file: &&DownloadFile| self.held.contains(&file.path);
        if own.is_empty() && !files.files.iter().any(|file| is_held(&file)) {
            return Ok(Left::Moved);
        }
        let begun = |file: &&DownloadFile| {
            let name = file.path.strip_prefix(&files.save_path);
            let is_here = name.is_ok_and(|name| own.contains(&self.path().join(name)));
            let empty =
                fs::symlink_metadata(&file.path).is_ok_and(|at| at.is_file() && at.len() == 0);
            is_here && empty && file.bytes > 0 && !is_held(file)
        };
        let begun = files.files.iter().filter(begun);
        Ok(Left::NotMoved(
            begun.map(|file| file.path.clone()).collect(),
        ))
    }

    /// Makes it, new and empty.
    fn make(&self) -> io::Result<()> {
        let parent = self.parent();
        match fs::create_dir(&parent) {
            // A link there leads elsewhere.
            Err(error)
                if error.kind() == io::ErrorKind::AlreadyExists
                    && fs::symlink_metadata(&parent)?.is_dir() => {}
            made => made?,
        }
        fs::create_dir(self.path())
    }

    /// Deletes it with everything in it.
    fn delete(&self) -> io::Result<()> {
        let parent = self.parent();
        if parent.is_symlink() {
            let leads = format!("{} is a link", parent.display());
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, leads));
        }
        confined::remove_dir_all(&self.save_path, &self.path())?;
        confined::remove_empty_dirs(&self.save_path, &parent);
        Ok(())
    }
}

/// Where the files are of a cross-seed that the client says are not in its folder.
enum Left {
    /// There, moved with nothing left behind, and none is a held one.
    Moved,
    /// Here still: the move failed, as when a folder of that name was there. The client began these
    /// files anew where it looks for them.
    NotMoved(Vec<PathBuf>),
}

/// Every file in `folder`, at any depth.
fn files_in(folder: &Path) -> io::Result<HashSet<PathBuf>> {
    let mut files = HashSet::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        let entries = match fs::read_dir(&folder) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            entries => entries?,
        };
        for entry in entries {
            let entry = entry?;
            match entry.file_type()?.is_dir() {
                true => folders.push(entry.path()),
                false => _ = files.insert(entry.path()),
            }
        }
    }
    Ok(files)
}

/// How a cross-seed leaves the client.
#[derive(Clone)]
pub(crate) struct Leaving {
    /// The files go with it: they are its own, and no longer in its folder.
    pub(crate) files: RemoveFiles,
    /// Why files stay, if some do.
    pub(crate) kept: Option<String>,
    /// Where it is saved, when that can be a folder of its own.
    pub(crate) save_path: Option<PathBuf>,
    /// To delete once it is gone, in this folder.
    begun: (PathBuf, Vec<PathBuf>),
}

/// Of any other Download: with its files, unless `kept` says why not.
impl From<Option<String>> for Leaving {
    fn from(kept: Option<String>) -> Self {
        let files = match kept {
            None => RemoveFiles::Delete,
            Some(_) => RemoveFiles::Keep,
        };
        Self {
            files,
            ..Self::keeping(kept)
        }
    }
}

impl Leaving {
    /// [`Engine::clear_seed_folders`] deletes its folder once it is gone from the client.
    pub(crate) fn keeping(kept: Option<String>) -> Self {
        Self {
            files: RemoveFiles::Keep,
            kept,
            save_path: None,
            begun: (PathBuf::new(), Vec::new()),
        }
    }

    pub(crate) fn delete_begun(&self) {
        let (folder, files) = &self.begun;
        for file in files {
            if let Err(error) = confined::remove_file(folder, file) {
                tracing::warn!(path = %file.display(), %error, "an empty file of a cross-seed stays");
            }
        }
    }
}

fn all((first, others): &(ClientDownloadId, Vec<ClientDownloadId>)) -> Vec<ClientDownloadId> {
    std::iter::once(first).chain(others).cloned().collect()
}

/// Each id a client can know the torrent by.
pub(crate) fn ids_of(hashes: &TorrentHashes) -> Vec<ClientDownloadId> {
    all(&ids(hashes))
}

/// The hash the torrent's folder is named after, and the other one of a hybrid.
fn ids(hashes: &TorrentHashes) -> (ClientDownloadId, Vec<ClientDownloadId>) {
    let (first, second) = match hashes {
        TorrentHashes::V1(hash) | TorrentHashes::V2(hash) => (hash, None),
        TorrentHashes::Hybrid { v1, v2 } => (v1, Some(v2)),
    };
    let second = second.map(|hash| ClientDownloadId::new(hash.as_str()));
    (
        ClientDownloadId::new(first.as_str()),
        second.into_iter().collect(),
    )
}

/// How a torrent's files stand against a held Download's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Partial {
    /// Each file's path in the torrent.
    names: Vec<PathBuf>,
    /// The bytes left for the client to download.
    pub(crate) to_fetch: u64,
}

/// Finds each video and archive of the `listed` files among those of `own` by its size, and by its
/// name where several have that size. Every one must be held. All else is left to download, a held
/// one too: a small file can lie in edge pieces alone, which nothing proves. `Err` says why not.
pub(crate) fn pair(
    listed: Vec<DownloadFile>,
    own: &DownloadFiles,
    pieces: &TorrentPieces,
    limits: &SecuritySettings,
) -> Result<(Vec<PieceFile>, Partial), String> {
    if !may_hold_media(listed.iter().map(|file| file.path.as_path())) {
        return Err(NO_VIDEO.into());
    }
    let is_main = |path: &Path| is_main_video(path) || archive(path).is_some();
    let mut files = Vec::with_capacity(listed.len());
    for file in &listed {
        let held = match is_main(&file.path) {
            true => Some(held_as(file, own).ok_or(FILES_DIFFER)?),
            false => None,
        };
        if held.is_some() && files.iter().any(|known: &PieceFile| known.held == held) {
            return Err(FILES_DIFFER.into());
        }
        files.push(PieceFile {
            bytes: file.bytes,
            held,
        });
    }
    let to_fetch = pieces.to_fetch(&files).ok_or(FILES_DIFFER)?;
    // With nothing to prove, it can be anything.
    if to_fetch == files.iter().map(|file| file.bytes).sum::<u64>() {
        return Err(FILES_DIFFER.into());
    }
    if let Some(past) = past_limit(pieces, to_fetch, limits) {
        return Err(past);
    }
    let names = listed.into_iter().map(|file| file.path).collect();
    Ok((files, Partial { names, to_fetch }))
}

/// Why a torrent is past the limits; `None` within them. An edge piece is not proved, so with larger
/// ones too much of a held video stays unproved.
pub(crate) fn past_limit(
    pieces: &TorrentPieces,
    to_fetch: u64,
    limits: &SecuritySettings,
) -> Option<String> {
    let piece = limits.max_partial_piece_size;
    let download = limits.max_partial_download;
    if pieces.piece_bytes() > piece.bytes() {
        Some(format!("its pieces are larger than {piece}"))
    } else if to_fetch > download.bytes() {
        Some(format!("more than {download} to download"))
    } else {
        None
    }
}

/// The held file that `file` of a torrent is. `None` when none has its size, or several do and no
/// name tells which it is.
fn held_as(file: &DownloadFile, own: &DownloadFiles) -> Option<PathBuf> {
    let same_size: Vec<&Path> = (own.files.iter())
        .filter(|held| held.bytes == file.bytes)
        .map(|held| held.path.as_path())
        .collect();
    let only = |same: &dyn Fn(&Path) -> bool| {
        let mut found = same_size.iter().filter(|held| same(held));
        found.next().filter(|_| found.next().is_none())
    };
    let full = own.save_path.join(&file.path);
    only(&|_| true)
        .or_else(|| only(&|held| *held == *full))
        .or_else(|| only(&|held| held.file_name() == file.path.file_name()))
        .map(|held| held.to_path_buf())
}

/// Whether both names are of one file.
fn is_link(held: &Path, link: &Path) -> io::Result<bool> {
    let (held, link) = (fs::metadata(held)?, fs::symlink_metadata(link)?);
    Ok((link.dev(), link.ino()) == (held.dev(), held.ino()))
}

/// What came of making a cross-seed's folder.
pub(crate) enum SeedFolderMade {
    Made(PathBuf),
    /// The last try's is not deleted yet.
    NotYet,
    PutOff(String),
    No(String),
}

enum Recorded {
    New,
    /// Some Job has it on record.
    Already,
    /// Something nobody recorded is there. On record it would be deleted.
    Taken,
}

fn record_folder(
    connection: &mut Connection,
    job_id: &JobId,
    folder: SeedFolder,
) -> Result<Recorded, StoreError> {
    let transaction = connection.transaction()?;
    let path = folder.path();
    if (recorded(&transaction)?.iter()).any(|(_, known)| known.path() == path) {
        return Ok(Recorded::Already);
    }
    if fs::symlink_metadata(&path).is_ok() {
        return Ok(Recorded::Taken);
    }
    let mut record = job::read(&transaction, job_id)?;
    record.seed_folders.push(folder);
    job::write(&transaction, &record)?;
    transaction.commit()?;
    Ok(Recorded::New)
}

/// Every folder on record, with its Job.
fn recorded(connection: &Connection) -> Result<Vec<(JobId, SeedFolder)>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT id, body FROM job WHERE json_extract(body, '$.seed_folders') IS NOT NULL
         ORDER BY id",
    )?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, JobId>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut folders = Vec::new();
    for (id, body) in rows {
        let record: JobRecord = record::decode("job", id.as_str(), &body)?;
        folders.extend((record.seed_folders.into_iter()).map(|folder| (id.clone(), folder)));
    }
    Ok(folders)
}

/// Those whose torrent no Job has in the client.
fn unheld(connection: &Connection) -> Result<Vec<(JobId, SeedFolder)>, StoreError> {
    let mut unheld = Vec::new();
    for (job_id, folder) in recorded(connection)? {
        let mut held = false;
        for id in &folder.ids() {
            held |=
                (job::download_holders(connection, id)?.iter()).any(job::DownloadHolder::in_client);
        }
        if !held {
            unheld.push((job_id, folder));
        }
    }
    Ok(unheld)
}

/// No longer Bowerbird's to delete.
fn forget(
    connection: &mut Connection,
    job_id: &JobId,
    folder: &SeedFolder,
) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    let mut record = job::read(&transaction, job_id)?;
    record.seed_folders.retain(|known| known != folder);
    job::write(&transaction, &record)?;
    Ok(transaction.commit()?)
}

/// What became of a folder no torrent is held in.
enum Cleared {
    Gone,
    /// Asked again next round.
    NotYet,
    /// It stays, and why.
    Stays(String),
}

impl Engine {
    /// Makes the folder of the Job's cross-seed and hard links each held file into it. What a
    /// failure leaves there goes the next round.
    pub(crate) async fn make_seed_folder(
        &self,
        client: &dyn DownloadClient,
        job_id: &JobId,
        (own, hashes): (&DownloadFiles, &TorrentHashes),
        (files, partial): (&[PieceFile], &Partial),
    ) -> Result<SeedFolderMade, StoreError> {
        // The Download is a cross-seed another Job took: its folder is deleted as a whole.
        let save_path = &own.save_path;
        if (save_path.components()).any(|part| part.as_os_str() == SEED_FOLDERS) {
            return Ok(SeedFolderMade::No(FILES_DIFFER.to_owned()));
        }
        let at = vec![DownloadFile {
            path: save_path.clone(),
            bytes: 0,
        }];
        if let Some(reason) = self.inside_library(at).await {
            return Ok(SeedFolderMade::No(reason));
        }
        let folder = SeedFolder::of(own, hashes, client);
        let path = folder.path();
        match self.keeps_folder(&folder.save_path).await {
            Ok(None) => {}
            Ok(Some(reason)) => return Ok(SeedFolderMade::PutOff(reason)),
            Err(error) => return Ok(SeedFolderMade::PutOff(error.message)),
        }
        let (job, recording) = (job_id.clone(), folder.clone());
        let recorded = (self.inner.store).call(move |c| record_folder(c, &job, recording));
        match recorded.await? {
            Recorded::New => {}
            Recorded::Already => return Ok(SeedFolderMade::NotYet),
            Recorded::Taken => return Ok(SeedFolderMade::No(taken(&path))),
        }
        let making = folder.clone();
        let made = tokio::task::spawn_blocking(move || making.make()).await;
        match made.unwrap_or_else(|error| Err(io::Error::other(error))) {
            Ok(()) => {}
            Err(error) => {
                if error.kind() == io::ErrorKind::AlreadyExists {
                    self.forget_seed_folder(job_id, &folder).await?;
                    return Ok(SeedFolderMade::No(taken(&path)));
                }
                let reason = format!("{}: {error}", path.display());
                return Ok(SeedFolderMade::No(reason));
            }
        }
        Ok(
            match self.link_into(&folder, job_id, files, partial).await {
                Ok(()) => SeedFolderMade::Made(path),
                Err(reason) => SeedFolderMade::No(reason),
            },
        )
    }

    async fn link_into(
        &self,
        folder: &SeedFolder,
        job_id: &JobId,
        files: &[PieceFile],
        partial: &Partial,
    ) -> Result<(), String> {
        for (file, name) in files.iter().zip(&partial.names) {
            let Some(held) = &file.held else { continue };
            let link = folder.path().join(name);
            let source = SourcePath::in_download(&folder.save_path, held);
            let into = link.parent().unwrap_or(&link);
            (tokio::fs::create_dir_all(into).await)
                .map_err(|error| format!("{}: {error}", into.display()))?;
            let placed = (self.inner.plugins.placer)
                .place_file(
                    source,
                    DestinationPath::new(&link),
                    job_id,
                    &[PlacementMethod::Hardlink],
                    None,
                )
                .await;
            match placed {
                Ok(_) => {}
                // No method works there.
                Err(error) if error.kind == ErrorKind::Unavailable => {
                    return Err(CANNOT_LINK.to_owned());
                }
                Err(error) => return Err(error.message),
            }
            let held = held.clone();
            let linked = tokio::task::spawn_blocking(move || is_link(&held, &link)).await;
            match linked.unwrap_or_else(|error| Err(io::Error::other(error))) {
                Ok(true) => {}
                Ok(false) => return Err(CANNOT_LINK.to_owned()),
                Err(error) => return Err(error.to_string()),
            }
        }
        Ok(())
    }

    /// Deletes the folder of each cross-seed that is no longer in the client: one that ended, and
    /// one a restart or a refused add cut short, which is taken out of the client first. `Err`
    /// while the client does not answer.
    pub(crate) async fn clear_seed_folders(
        &self,
        client: &dyn DownloadClient,
    ) -> Result<(), OperationError> {
        for (job_id, folder) in self.inner.store.call(|c| unheld(c)).await? {
            match self.clear_seed_folder(client, &folder).await? {
                Cleared::NotYet => continue,
                Cleared::Gone => {}
                Cleared::Stays(reason) => {
                    let path = folder.path();
                    tracing::warn!(%job_id, path = %path.display(), %reason, "a cross-seed's folder stays");
                }
            }
            self.forget_seed_folder(&job_id, &folder).await?;
        }
        Ok(())
    }

    async fn clear_seed_folder(
        &self,
        client: &dyn DownloadClient,
        folder: &SeedFolder,
    ) -> Result<Cleared, OperationError> {
        if (client.kind(), client.address()) != (folder.client, folder.client_address.clone()) {
            return Ok(Cleared::Stays("it is in another download client".into()));
        }
        let listed = client.downloads(&folder.ids()).await;
        self.client_said(&listed).await;
        if let Some(download) = listed?.first() {
            let id = &download.client_download_id;
            if !self.is_only_in(client, id, folder).await? {
                return Ok(Cleared::Stays("its torrent has files elsewhere".into()));
            }
            if let Some(reason) = self.shared(client, id).await {
                return Ok(Cleared::Stays(reason));
            }
            let removed = client.remove(id, RemoveFiles::Keep).await;
            self.client_said(&removed).await;
            return match removed {
                Err(error) if error.kind == ErrorKind::Unavailable => Err(error),
                Err(error) if error.kind != ErrorKind::NotFound => {
                    Ok(Cleared::Stays(error.message))
                }
                _ => Ok(Cleared::NotYet),
            };
        }
        let path = folder.path();
        let there = tokio::task::spawn_blocking(move || fs::symlink_metadata(path)).await;
        if matches!(there, Ok(Err(error)) if error.kind() == io::ErrorKind::NotFound) {
            return Ok(Cleared::Gone);
        }
        if self.keeps_folder(&folder.path()).await?.is_some() {
            return Ok(Cleared::NotYet);
        }
        let deleting = folder.clone();
        let deleted = tokio::task::spawn_blocking(move || deleting.delete()).await;
        Ok(match deleted {
            Ok(Ok(())) => Cleared::Gone,
            Ok(Err(error)) => Cleared::Stays(error.to_string()),
            Err(error) => Cleared::Stays(error.to_string()),
        })
    }

    /// Whether every file the client names for the Download is in the cross-seed's folder.
    pub(crate) async fn is_only_in(
        &self,
        client: &dyn DownloadClient,
        id: &ClientDownloadId,
        folder: &SeedFolder,
    ) -> Result<bool, OperationError> {
        let files = self.client_files(client, id).await?;
        let files = files.map(|files| files.files).unwrap_or_default();
        Ok(!files.is_empty() && files.iter().all(|file| folder.has(&file.path)))
    }

    /// The files the client names for the Download. `Err` while it does not answer.
    pub(crate) async fn client_files(
        &self,
        client: &dyn DownloadClient,
        id: &ClientDownloadId,
    ) -> Result<Option<DownloadFiles>, OperationError> {
        let files = client.files(id).await;
        self.client_said(&files).await;
        match files {
            Err(error) if error.kind == ErrorKind::Unavailable => Err(error),
            files => Ok(files.ok()),
        }
    }

    /// How the Partial cross-seed `id` leaves the client. Where the client moved it out of its own
    /// folder, its files go with it from there; a held file never does.
    pub(crate) async fn leaving(
        &self,
        client: &dyn DownloadClient,
        id: &ClientDownloadId,
        (job_id, folder): &(JobId, SeedFolder),
    ) -> Result<Leaving, OperationError> {
        let files = self.client_files(client, id).await?;
        let Some(files) = files.filter(|files| folder.is_left_by(files)) else {
            let kept = self.shared(client, id).await;
            if kept.is_some() {
                self.forget_seed_folder(job_id, folder).await?;
            }
            return Ok(Leaving::keeping(kept));
        };
        let kept = self.keeps(Ok(files.clone())).await?;
        if kept.is_some() {
            return Ok(Leaving::keeping(kept));
        }
        let save_path = files.save_path.clone();
        let own = folder.clone();
        let left = tokio::task::spawn_blocking(move || own.left(&files)).await;
        match left.unwrap_or_else(|error| Err(io::Error::other(error))) {
            Ok(Left::Moved) => {
                let kept = self.shared(client, id).await;
                Ok(match kept {
                    None => Leaving {
                        files: RemoveFiles::Delete,
                        ..Leaving::keeping(None)
                    },
                    kept => Leaving::keeping(kept),
                })
            }
            // Another torrent over the files it names says nothing of those in its folder.
            Ok(Left::NotMoved(begun)) => Ok(Leaving {
                begun: (save_path, begun),
                ..Leaving::keeping(None)
            }),
            Err(error) => Ok(Leaving::keeping(Some(error.to_string()))),
        }
    }

    /// Why nothing may be deleted at `path`, if so: it is in a Media path, or none can be asked.
    async fn keeps_folder(&self, path: &Path) -> Result<Option<String>, OperationError> {
        let files = vec![DownloadFile {
            path: path.to_owned(),
            bytes: 0,
        }];
        let save_path = path.to_owned();
        self.keeps(Ok(DownloadFiles { save_path, files })).await
    }

    /// The own folder of the Download `id`, with its Job, when it is a Partial cross-seed.
    pub(crate) async fn seed_folder_of(
        &self,
        id: &ClientDownloadId,
    ) -> Result<Option<(JobId, SeedFolder)>, StoreError> {
        let id = id.clone();
        let find = move |c: &mut Connection| {
            let all = recorded(c)?;
            Ok((all.into_iter()).find(|(_, folder)| folder.ids().contains(&id)))
        };
        self.inner.store.call(find).await
    }

    pub(crate) async fn forget_seed_folder(
        &self,
        job_id: &JobId,
        folder: &SeedFolder,
    ) -> Result<(), StoreError> {
        let (job_id, folder) = (job_id.clone(), folder.clone());
        (self.inner.store)
            .call(move |c| forget(c, &job_id, &folder))
            .await
    }
}

fn taken(path: &Path) -> String {
    format!("{} is there already", path.display())
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests set up their own files")]
mod tests {
    use bowerbird_core::Size;
    use bowerbird_core::fake::torrent_of_files;
    use bowerbird_core::unambiguous_torrent_files;

    use super::*;

    /// On record, a restart would have it deleted.
    #[tokio::test]
    async fn a_folder_that_is_there_already_is_never_recorded() {
        let dir = tempfile::tempdir().unwrap();
        let folder = SeedFolder {
            save_path: dir.path().to_owned(),
            ids: (ClientDownloadId::new("theirs"), Vec::new()),
            held: Vec::new(),
            client: DownloadClientKind::Qbittorrent,
            client_address: String::new(),
        };
        fs::create_dir_all(folder.path()).unwrap();
        let recorded = (bowerbird_wants::testing::store(&dir))
            .call(move |c| record_folder(c, &JobId::generate(), folder))
            .await;
        assert!(matches!(recorded.unwrap(), Recorded::Taken));
    }

    /// A held Download against the files of another torrent, in pieces of 10 bytes: which held
    /// file each video and archive is, and what is left to download, 40 bytes at most.
    #[test]
    fn every_video_and_archive_is_held_and_the_rest_is_small_enough_to_download() {
        type Files<'a> = &'a [(&'a str, usize)];
        type Found<'a> = Result<(&'a [&'a str], u64), &'static str>;
        let held: Files = &[("a.mkv", 100), ("a.nfo", 5)];
        let two: Files = &[("a.mkv", 100), ("b.mkv", 100)];
        let parts: Files = &[("a.rar", 50), ("a.r00", 50), ("a.r01", 7)];
        let cases: [(&str, Files, Files, Found); 21] = [
            (
                "another nfo",
                held,
                &[("a.mkv", 100), ("a.nfo", 6)],
                Ok((&["a.mkv", ""], 6)),
            ),
            (
                "an nfo of one size",
                held,
                &[("a.mkv", 100), ("a.nfo", 5)],
                Ok((&["a.mkv", ""], 5)),
            ),
            (
                "its nfo first",
                held,
                &[("a.nfo", 6), ("a.mkv", 100)],
                Ok((&["", "a.mkv"], 10)),
            ),
            (
                "a sample",
                held,
                &[("a.mkv", 100), ("Sample/a-sample.mkv", 9)],
                Ok((&["a.mkv", ""], 9)),
            ),
            ("fewer files", held, &[("a.mkv", 100)], Ok((&["a.mkv"], 0))),
            (
                "an empty file",
                held,
                &[("a.mkv", 100), ("a.txt", 0)],
                Ok((&["a.mkv", ""], 0)),
            ),
            (
                "the video renamed",
                held,
                &[("z.mkv", 100)],
                Ok((&["a.mkv"], 0)),
            ),
            (
                "the video in a folder",
                held,
                &[("z/a.mkv", 100)],
                Ok((&["a.mkv"], 0)),
            ),
            (
                "as much as may be",
                held,
                &[("a.mkv", 100), ("a.srt", 40)],
                Ok((&["a.mkv", ""], 40)),
            ),
            (
                "a byte more",
                held,
                &[("a.mkv", 100), ("a.srt", 41)],
                Err("more than 40B to download"),
            ),
            (
                "an edge piece more",
                held,
                &[("a.srt", 41), ("a.mkv", 100)],
                Err("more than 40B to download"),
            ),
            (
                "a video one byte longer",
                held,
                &[("a.mkv", 101)],
                Err(FILES_DIFFER),
            ),
            (
                "one more video",
                held,
                &[("a.mkv", 100), ("b.mkv", 9)],
                Err(FILES_DIFFER),
            ),
            ("no video", held, &[("a.nfo", 5)], Err(NO_VIDEO)),
            (
                "nothing to prove",
                &[("a.mkv", 9)],
                &[("a.mkv", 9), ("a.nfo", 9)],
                Err(FILES_DIFFER),
            ),
            (
                "two of one size by name",
                two,
                &[("b.mkv", 100)],
                Ok((&["b.mkv"], 0)),
            ),
            (
                "two of one size, no name",
                two,
                &[("c.mkv", 100)],
                Err(FILES_DIFFER),
            ),
            (
                "one held file for two",
                held,
                &[("a.mkv", 100), ("b.mkv", 100)],
                Err(FILES_DIFFER),
            ),
            (
                "every part",
                parts,
                parts,
                Ok((&["a.rar", "a.r00", "a.r01"], 0)),
            ),
            ("a part missing", &parts[..2], parts, Err(FILES_DIFFER)),
            (
                "an archive for the video",
                held,
                &[("a.zip", 9)],
                Err(FILES_DIFFER),
            ),
        ];
        let limits = SecuritySettings {
            max_partial_download: Size::from_bytes(40),
            ..SecuritySettings::default()
        };
        for (case, held, listed, wanted) in cases {
            let save_path = PathBuf::from("/downloads");
            let own = DownloadFiles {
                files: (held.iter())
                    .map(|(name, bytes)| DownloadFile {
                        path: save_path.join("a").join(name),
                        bytes: *bytes as u64,
                    })
                    .collect(),
                save_path,
            };
            let zeros = [0; 200];
            let listed: Vec<_> = (listed.iter())
                .map(|(name, bytes)| (*name, &zeros[..*bytes]))
                .collect();
            let torrent = torrent_of_files("a", &listed, 10).0;
            let files = unambiguous_torrent_files(&torrent).unwrap();
            let pieces = TorrentPieces::of(&torrent).unwrap();
            let found = pair(files, &own, &pieces, &limits).map(|(files, partial)| {
                let held = files.into_iter().map(|file| file.held);
                (held.collect::<Vec<_>>(), partial.to_fetch)
            });
            let wanted = wanted.map_err(str::to_owned).map(|(held, to_fetch)| {
                let path = |name: &&str| Path::new("/downloads/a").join(name);
                let held = (held.iter()).map(|name| (!name.is_empty()).then(|| path(name)));
                (held.collect::<Vec<_>>(), to_fetch)
            });
            assert_eq!(found, wanted, "{case}");
        }
    }

    #[test]
    fn a_partial_cross_seed_has_pieces_within_the_limit() {
        const MIB: u64 = 1 << 20;
        let save_path = PathBuf::from("/downloads");
        let video = |path| DownloadFile {
            path,
            bytes: 64 * MIB,
        };
        let own = DownloadFiles {
            files: vec![video(save_path.join("a.mkv"))],
            save_path,
        };
        let limits = SecuritySettings::default();
        let lower = SecuritySettings {
            max_partial_piece_size: Size::from_bytes(16 * MIB - 1),
            ..limits.clone()
        };
        let higher = SecuritySettings {
            max_partial_piece_size: Size::from_bytes(32 * MIB),
            ..limits.clone()
        };
        for (case, piece_bytes, limits, taken) in [
            ("pieces taken by default", 16 * MIB, &limits, true),
            ("the next size by default", 32 * MIB, &limits, false),
            ("a byte over a lower limit", 16 * MIB, &lower, false),
            ("as large as a higher limit", 32 * MIB, &higher, true),
        ] {
            let nfo = DownloadFile {
                path: "a.nfo".into(),
                bytes: 1,
            };
            let count = (64 * MIB + nfo.bytes).div_ceil(piece_bytes);
            let hashes = "h".repeat(usize::try_from(count).unwrap() * 20);
            let torrent = format!(
                "d4:infod12:piece lengthi{piece_bytes}e6:pieces{}:{hashes}ee",
                hashes.len()
            );
            let pieces = TorrentPieces::of(torrent.as_bytes()).unwrap();
            let found = pair(vec![video("a.mkv".into()), nfo], &own, &pieces, limits);
            let wanted = match taken {
                true => Ok(1),
                false => Err(format!(
                    "its pieces are larger than {}",
                    limits.max_partial_piece_size
                )),
            };
            assert_eq!(found.map(|(_, partial)| partial.to_fetch), wanted, "{case}");
        }
    }
}
